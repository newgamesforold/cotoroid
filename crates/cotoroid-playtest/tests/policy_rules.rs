// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules added to the bot policy, on synthetic observations.

use std::collections::BTreeMap;

use cotoroid_content::plot::{EdgeKind, NodeKind, PlotGraph};
use cotoroid_core::World;
use cotoroid_playtest::{
    Decision, Observation, Policy, RoutePolicy, runner::synthetic_module_view,
};
use cotoroid_protocol::{
    ActionId, ActionKind, ActionPhase, ActionTargetView, Affordance, AttackEndReason, AttackMode,
    CharacterStatusView, ConversationId, CoreCommand, CoreEvent, CurrentActionView, DeathCause,
    DefaultAction, DialogueEndReason, DialogueIdentityView, DialogueKind, DialogueNodeId,
    DialoguePhase, DialogueText, DialogueView, EntityDescriptor, EntityId, EntityKind, EntityView,
    Facing, InteractEffect, LevelUpChoices, LevelUpRefusal, ModuleView, Position, Query,
    QueryResult, QueueMode, ScriptHook, ScriptObject, ScriptOutcome, ScriptSource, Tick,
    WorldSnapshot,
};

fn entity_view(id: EntityId, kind: EntityKind, open: Option<bool>) -> EntityView {
    EntityView {
        id,
        kind,
        position: Position::new(0, 0, 0),
        facing: Facing(0),
        target: None,
        gait: None,
        dead: false,
        open,
        in_combat: false,
        right_weapon_model: None,
        left_weapon_model: None,
        combat_wield: 0,
    }
}

fn module_view(player: EntityId) -> ModuleView {
    let mut m = synthetic_module_view("end_m01aa");
    m.player = player;
    m.entities.push(EntityDescriptor {
        id: player,
        kind: EntityKind::Creature,
        tag: Some("player".to_string()),
        template: Some("p_scout".to_string()),
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    m
}

fn snapshot_of(player: EntityId) -> WorldSnapshot {
    let mut snapshot = World::synthetic(0).snapshot();
    snapshot.control.leader = Some(player);
    snapshot.control.party = vec![player];
    snapshot.entities = vec![entity_view(player, EntityKind::Creature, None)];
    // The companions already play Smart: the tactics rule has nothing to say.
    snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
    snapshot
}

fn status(actor: EntityId, pending_level: Option<u32>) -> QueryResult {
    status_doing(actor, pending_level, None)
}

fn status_doing(
    actor: EntityId,
    pending_level: Option<u32>,
    current_action: Option<CurrentActionView>,
) -> QueryResult {
    QueryResult::CharacterStatus(Some(CharacterStatusView {
        actor,
        alive: true,
        current_hp: 50,
        max_hp: 50,
        pending_level,
        skills: BTreeMap::new(),
        current_action,
    }))
}

fn creature_affordance(
    target: EntityId,
    distance_mm: u64,
    hostile: bool,
    line_of_sight: bool,
) -> Affordance {
    Affordance {
        target,
        kind: EntityKind::Creature,
        action: Some(if hostile {
            DefaultAction::Attack
        } else {
            DefaultAction::Talk
        }),
        distance_mm,
        in_range: false,
        line_of_sight: Some(line_of_sight),
        hostile: Some(hostile),
        open: None,
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    }
}

fn locked_door_affordance(target: EntityId) -> Affordance {
    Affordance {
        target,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 2000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: Vec::new(),
    }
}

/// The results of the first query round, as the runner hands them over.
fn results(player: EntityId, affordances: Vec<Affordance>) -> Vec<QueryResult> {
    vec![
        status(player, None),
        QueryResult::Affordances(affordances),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ]
}

/// One policy, one module, one snapshot; `step` decides at a given tick.
struct Rig {
    player: EntityId,
    policy: RoutePolicy,
    graph: PlotGraph,
    module: ModuleView,
    snapshot: WorldSnapshot,
}

impl Rig {
    fn new() -> Self {
        let player = EntityId::new(1, 0);
        Self {
            player,
            policy: RoutePolicy::new("end_m01ab"),
            graph: PlotGraph::new("test"),
            module: module_view(player),
            snapshot: snapshot_of(player),
        }
    }

    fn add(&mut self, id: EntityId, kind: EntityKind, open: Option<bool>) {
        self.snapshot.entities.push(entity_view(id, kind, open));
    }

    fn step(&mut self, tick: u64, events: &[CoreEvent], query_results: &[QueryResult]) -> Decision {
        self.snapshot.tick = Tick(tick);
        let obs = Observation {
            snapshot: &self.snapshot,
            events,
            module: &self.module,
            query_results,
            graph: &self.graph,
        };
        self.policy.decide(&obs)
    }
}

/// The order the bot gives for an attack (policy v9): the first mode of its
/// list, which the core refuses when the leader has no rank of it; then the
/// next mode is tried (`a_refused_attack_mode_is_not_tried_again`).
fn attack(actor: EntityId, target: EntityId) -> CoreCommand {
    CoreCommand::ModeAttack {
        actor,
        target,
        mode: AttackMode::RapidShot,
        queue: QueueMode::Replace,
    }
}

fn has_attack(dec: &Decision) -> bool {
    dec.commands.iter().any(|c| {
        matches!(
            c,
            CoreCommand::Attack { .. } | CoreCommand::ModeAttack { .. }
        )
    })
}

fn cinematic_line(player: EntityId, paused: bool, skippable: bool) -> WorldSnapshot {
    let mut snapshot = snapshot_of(player);
    snapshot.dialogue = Some(DialogueView {
        conversation: ConversationId(1),
        kind: DialogueKind::Cinematic,
        owner: ScriptObject::Entity(player),
        speaker: Some(player),
        listener: None,
        node: DialogueNodeId(7),
        entry: 0,
        text: DialogueText::default(),
        voice_resref: None,
        lip_resrefs: Vec::new(),
        replies: Vec::new(),
        phase: DialoguePhase::Speaking { ticks_left: 25 },
        paused,
        skippable,
        staging: None,
        active_camera: None,
        hides_held_items: false,
        hides_head_gear: false,
    });
    snapshot
}

fn decide_dialogue(snapshot: &WorldSnapshot, player: EntityId) -> Decision {
    let mut policy = RoutePolicy::new("end_m01ab");
    let graph = PlotGraph::new("test");
    let module = module_view(player);
    let query_results = vec![QueryResult::DialogueIdentity(Some(DialogueIdentityView {
        resref: "test_dlg".to_string(),
        entry: 0,
        conversation_id: ConversationId(1),
    }))];
    let obs = Observation {
        snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };
    policy.decide(&obs)
}

#[test]
fn a_skippable_cinematic_line_is_waited_out_never_skipped() {
    let player = EntityId::new(1, 0);
    let dec = decide_dialogue(&cinematic_line(player, false, true), player);
    assert_eq!(dec.commands, vec![CoreCommand::Wait]);
    assert_eq!(dec.reasons[0].code, "dialogue_wait_line");
}

#[test]
fn a_dialogue_a_script_paused_is_waited_out() {
    let player = EntityId::new(1, 0);
    let dec = decide_dialogue(&cinematic_line(player, true, true), player);
    assert_eq!(dec.commands, vec![CoreCommand::Wait]);
    assert_eq!(dec.reasons[0].code, "dialogue_paused_wait");
}

#[test]
fn a_creature_that_turns_hostile_is_attacked_once_it_is() {
    let mut rig = Rig::new();
    let creature = EntityId::new(264, 0);
    rig.add(creature, EntityKind::Creature, None);

    // Neutral: it is talked to or ignored, not attacked.
    let neutral = results(
        rig.player,
        vec![creature_affordance(creature, 4000, false, true)],
    );
    let dec = rig.step(10, &[], &neutral);
    assert!(!has_attack(&dec), "{:?}", dec.reasons);

    // The faction changed: the same creature is hostile now.
    let hostile = results(
        rig.player,
        vec![creature_affordance(creature, 4000, true, true)],
    );
    let dec = rig.step(20, &[], &hostile);
    assert_eq!(dec.commands, vec![attack(rig.player, creature)]);
}

#[test]
fn a_hostile_out_of_sight_is_pursued_while_in_combat() {
    let mut rig = Rig::new();
    let shooter = EntityId::new(15, 0);
    rig.snapshot.entities[0].in_combat = true;
    rig.add(shooter, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![creature_affordance(shooter, 24000, true, false)],
    );
    let dec = rig.step(5, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, shooter)]);
    assert_eq!(dec.reasons[0].code, "pursue_hostile_in_combat");
}

#[test]
fn a_hostile_out_of_sight_is_hunted_when_nothing_else_is_left() {
    let mut rig = Rig::new();
    let far = EntityId::new(5, 0);
    rig.add(far, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![creature_affordance(far, 40000, true, false)],
    );
    let dec = rig.step(5, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, far)]);
    assert_eq!(dec.reasons[0].code, "hunt_hostile");
}

#[test]
fn a_hostile_in_sight_comes_before_a_nearer_one_out_of_sight() {
    let mut rig = Rig::new();
    let seen = EntityId::new(6, 0);
    let unseen = EntityId::new(7, 0);
    rig.add(seen, EntityKind::Creature, None);
    rig.add(unseen, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![
            creature_affordance(unseen, 3000, true, false),
            creature_affordance(seen, 9000, true, true),
        ],
    );
    let dec = rig.step(5, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, seen)]);
}

#[test]
fn a_hostile_the_approach_failed_on_is_left_alone_until_the_world_changes() {
    let mut rig = Rig::new();
    let far = EntityId::new(5, 0);
    rig.add(far, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![creature_affordance(far, 40000, true, false)],
    );

    let failed = [CoreEvent::AttackEnded {
        tick: Tick(9),
        action: ActionId(1),
        actor: rig.player,
        target: far,
        rounds: 0,
        reason: AttackEndReason::Unreachable,
    }];
    assert!(!has_attack(&rig.step(10, &failed, &q)));
    // Nothing changed: still left alone.
    assert!(!has_attack(&rig.step(400, &[], &q)));

    // A door opens somewhere: the way may exist now.
    let opened = [CoreEvent::OpenStateChanged {
        tick: Tick(499),
        entity: EntityId::new(31, 0),
        open: true,
        by: None,
    }];
    let dec = rig.step(500, &opened, &q);
    assert_eq!(dec.reasons[0].code, "hunt_hostile");
}

/// The core holds a container's use while its lid opens: retrying a hostile out
/// of reach at that moment would break the use off.
#[test]
fn the_partys_own_container_counts_as_a_change_when_its_use_completes() {
    let mut rig = Rig::new();
    let far = EntityId::new(5, 0);
    let chest = EntityId::new(31, 0);
    rig.add(far, EntityKind::Creature, None);
    rig.add(chest, EntityKind::Placeable, None);
    let q = results(
        rig.player,
        vec![creature_affordance(far, 40000, true, false)],
    );
    let failed = [CoreEvent::AttackEnded {
        tick: Tick(9),
        action: ActionId(1),
        actor: rig.player,
        target: far,
        rounds: 0,
        reason: AttackEndReason::Unreachable,
    }];
    assert!(!has_attack(&rig.step(10, &failed, &q)));
    let player = rig.player;
    let lid = |tick, open| CoreEvent::OpenStateChanged {
        tick: Tick(tick),
        entity: chest,
        open,
        by: Some(player),
    };
    assert!(!has_attack(&rig.step(20, &[lid(19, true)], &q)));
    // Broken off, then opened again.
    assert!(!has_attack(&rig.step(30, &[lid(29, false)], &q)));
    assert!(!has_attack(&rig.step(40, &[lid(39, true)], &q)));
    let used = [CoreEvent::InteractionCompleted {
        tick: Tick(59),
        action: ActionId(2),
        actor: rig.player,
        target: chest,
        act: DefaultAction::OpenContainer,
        effect: InteractEffect::ContainerOpened,
        approach_ticks: 0,
        hooks: Vec::new(),
    }];
    let dec = rig.step(60, &used, &q);
    assert_eq!(dec.reasons[0].code, "hunt_hostile");
}

/// The order to use a container stands while its lid opens, and ends with the use.
#[test]
fn an_order_to_open_a_container_stands_while_the_lid_opens() {
    let mut rig = Rig::new();
    let chest = EntityId::new(31, 0);
    let door = EntityId::new(32, 0);
    rig.add(chest, EntityKind::Placeable, Some(true));
    rig.add(door, EntityKind::Door, Some(false));
    let mut q = results(rig.player, vec![far_door_affordance(door, false)]);
    // The first step takes the module in.
    let _ = rig.step(5, &[], &q);
    rig.policy.set_active_intent_for_tests(chest);
    let opening = CurrentActionView {
        kind: ActionKind::Interact,
        ..attacking(chest)
    };
    q[0] = status_doing(rig.player, None, Some(opening));
    let lid = CoreEvent::OpenStateChanged {
        tick: Tick(9),
        entity: chest,
        open: true,
        by: Some(rig.player),
    };
    let dec = rig.step(10, &[lid], &q);
    assert_eq!(dec.reasons[0].code, "active_intent_committed", "{dec:?}");
    assert!(dec.commands.is_empty());
    let used = CoreEvent::InteractionCompleted {
        tick: Tick(39),
        action: ActionId(2),
        actor: rig.player,
        target: chest,
        act: DefaultAction::OpenContainer,
        effect: InteractEffect::ContainerOpened,
        approach_ticks: 0,
        hooks: Vec::new(),
    };
    let dec = rig.step(40, &[used], &q);
    assert_ne!(dec.reasons[0].code, "active_intent_committed");
}

// ---- watched doors ------------------------------------------------------------

fn fail_to_open_click(
    tick: u64,
    actor: EntityId,
    door: EntityId,
    instructions: u64,
) -> Vec<CoreEvent> {
    vec![
        CoreEvent::InteractionCompleted {
            tick: Tick(tick),
            action: ActionId(tick),
            actor,
            target: door,
            act: DefaultAction::Open,
            effect: InteractEffect::Locked,
            approach_ticks: 0,
            hooks: vec![ScriptHook::FailToOpen],
        },
        CoreEvent::ScriptRan {
            tick: Tick(tick),
            script: "gate".to_string(),
            caller: ScriptObject::Entity(door),
            source: ScriptSource::Hook(ScriptHook::FailToOpen),
            outcome: ScriptOutcome::Completed,
            instructions,
        },
    ]
}

fn died(tick: u64, entity: EntityId) -> CoreEvent {
    CoreEvent::Died {
        tick: Tick(tick),
        entity,
        killer: None,
        cause: DeathCause::Damage,
    }
}

fn door_rig() -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let door = EntityId::new(34, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(rig.player, vec![locked_door_affordance(door)]);
    (rig, door, q)
}

#[test]
fn a_locked_door_is_clicked_again_after_the_world_changed() {
    let (mut rig, door, q) = door_rig();
    rig.step(10, &fail_to_open_click(10, rig.player, door, 765), &q);

    let dec = rig.step(200, &[died(199, EntityId::new(9, 0))], &q);
    assert_eq!(dec.reasons[0].code, "door_retry");
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Interact {
            actor: rig.player,
            target: door,
            queue: QueueMode::Replace,
        }]
    );
}

#[test]
fn a_locked_door_that_is_part_of_the_wall_is_left_alone() {
    let mut rig = Rig::new();
    let door = EntityId::new(34, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let orders = |rig: &mut Rig, unavailable| {
        let mut aff = locked_door_affordance(door);
        aff.unavailable = unavailable;
        let q = results(rig.player, vec![aff]);
        let dec = rig.step(10, &[], &q);
        dec.goal.is_some_and(|g| g.entity_id == Some(door))
    };
    let wall = RejectReason::CannotInteract(cotoroid_protocol::Unavailable::NotUseable);
    assert!(!orders(&mut rig, Some(wall)));
    let (mut rig, _, _) = door_rig();
    assert!(orders(&mut rig, None));
}

#[test]
fn a_locked_door_is_not_clicked_again_when_nothing_changed() {
    let (mut rig, door, q) = door_rig();
    rig.step(10, &fail_to_open_click(10, rig.player, door, 765), &q);
    for tick in [200, 900, 2000] {
        let dec = rig.step(tick, &[], &q);
        assert!(
            dec.reasons.iter().all(|r| r.code != "door_retry"),
            "{:?}",
            dec.reasons
        );
    }
}

#[test]
fn a_script_that_runs_differently_is_clicked_again_without_another_change() {
    let (mut rig, door, q) = door_rig();
    rig.step(10, &fail_to_open_click(10, rig.player, door, 765), &q);
    // The second click ran another branch (more instructions); no other event
    // happened, yet the answer is news: the next click is sent at once.
    let dec = rig.step(11, &fail_to_open_click(11, rig.player, door, 1535), &q);
    assert_eq!(dec.reasons[0].code, "door_retry");
}

#[test]
fn a_door_that_gives_the_same_answer_every_time_is_given_up_after_a_few_clicks() {
    let (mut rig, door, q) = door_rig();
    let mut tick = 10;
    let mut retries = 0;
    for _ in 0..12 {
        let mut events = fail_to_open_click(tick, rig.player, door, 774);
        events.push(CoreEvent::DialogueEnded {
            tick: Tick(tick),
            conversation: ConversationId(tick),
            reason: DialogueEndReason::Finished,
        });
        // The click and its conversation arrive together, then time passes.
        for t in [tick, tick + 400] {
            let evs: &[CoreEvent] = if t == tick { &events } else { &[] };
            if rig.step(t, evs, &q).reasons[0].code == "door_retry" {
                retries += 1;
            }
        }
        tick += 800;
    }
    assert!(
        retries >= 2,
        "conversations between clicks allow a few retries: {retries}"
    );
    assert!(retries <= 4, "but not for ever: {retries}");
}

#[test]
fn a_door_that_opened_is_not_clicked_again() {
    let (mut rig, door, q) = door_rig();
    rig.step(10, &fail_to_open_click(10, rig.player, door, 765), &q);
    let opened = [CoreEvent::OpenStateChanged {
        tick: Tick(99),
        entity: door,
        open: true,
        by: None,
    }];
    rig.step(100, &opened, &q);
    // A script shut it again; the snapshot shows it closed.
    let dec = rig.step(900, &[died(899, EntityId::new(9, 0))], &q);
    assert!(dec.reasons.iter().all(|r| r.code != "door_retry"));
}

#[test]
fn a_busy_leader_is_not_sent_to_click_a_door_again() {
    let (mut rig, door, q) = door_rig();
    rig.step(10, &fail_to_open_click(10, rig.player, door, 765), &q);
    let busy = vec![
        status_doing(
            rig.player,
            None,
            Some(CurrentActionView {
                action_id: ActionId(5),
                kind: ActionKind::Interact,
                phase: ActionPhase::Approaching,
                target: Some(ActionTargetView::Entity(EntityId::new(38, 0))),
            }),
        ),
        QueryResult::Affordances(vec![locked_door_affordance(door)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let dec = rig.step(200, &[died(199, EntityId::new(9, 0))], &busy);
    assert!(dec.reasons.iter().all(|r| r.code != "door_retry"));
}

// ---- level-ups ----------------------------------------------------------------

#[test]
fn a_level_up_answer_that_arrives_alone_is_applied_to_the_actor_asked_for() {
    let mut rig = Rig::new();
    let first = vec![
        status(rig.player, Some(2)),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let dec = rig.step(5, &[], &first);
    assert_eq!(
        dec.queries,
        vec![Query::DefaultLevelUpChoices { actor: rig.player }]
    );

    // The runner drops the earlier results: only the answer is left.
    let choices = LevelUpChoices {
        class: Some(2),
        skills: vec![(0, 1)],
        feats: Vec::new(),
        powers: Vec::new(),
        fill_automatic: true,
        abilities: Vec::new(),
    };
    let alone = vec![QueryResult::DefaultLevelUpChoices(Ok(choices.clone()))];
    let dec = rig.step(5, &[], &alone);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::LevelUp {
            actor: rig.player,
            choices,
        }]
    );
    assert_eq!(dec.reasons[0].code, "level_up");
}

#[test]
fn a_refused_level_up_is_not_asked_for_for_ever() {
    let mut rig = Rig::new();
    let first = vec![
        status(rig.player, Some(2)),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let refused = vec![QueryResult::DefaultLevelUpChoices(Err(
        LevelUpRefusal::NoPendingLevel,
    ))];
    let mut asked = 0;
    for tick in 0..40 {
        let dec = rig.step(tick, &[], &first);
        if dec.queries.is_empty() {
            break;
        }
        asked += 1;
        let _ = rig.step(tick, &[], &refused);
    }
    assert!((1..40).contains(&asked), "asked {asked} times");
}

// ---- the medpac budget and the retry of a blocked hunt --------------

use cotoroid_protocol::{
    DamageCause, DamagePrevented, ItemId, ItemOptionsView, ItemUseCategory, ItemView,
    LegalTargetKinds,
};

const MEDPAC: ItemId = ItemId(100);

/// A leader with `hp` of `max_hp`, a stack of `stack` healing items in the pack
/// and the answer to the item-options query already in the results.
fn heal_results(player: EntityId, hp: i32, max_hp: i32, stack: u32) -> Vec<QueryResult> {
    vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: hp,
            max_hp,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![ItemView {
            item: MEDPAC,
            base_item: 1,
            stack,
            tag: "medpac".to_string(),
            equip_slots: 0,
            usable: true,
            text: cotoroid_protocol::ItemText::default(),
        }]),
        QueryResult::Journal(Vec::new()),
        QueryResult::ItemOptions(Some(ItemOptionsView {
            item: MEDPAC,
            activation_power: Some(1),
            raw_talent_category: Some(1),
            use_category: ItemUseCategory::HealingItem,
            legal_target_kinds: LegalTargetKinds {
                self_target: true,
                creature: true,
                placeable: false,
                door: false,
                item: false,
            },
            charges: None,
            stack_size: stack,
            equipment: Vec::new(),
        })),
    ]
}

fn healed(dec: &Decision) -> bool {
    dec.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::UseItem { .. }))
}

fn damaged(
    tick: u64,
    target: EntityId,
    amount: i32,
    prevented: Option<DamagePrevented>,
) -> CoreEvent {
    CoreEvent::Damaged {
        tick: Tick(tick),
        target,
        source: None,
        cause: DamageCause::Effect,
        amount,
        damage_type: 0,
        applied: if prevented.is_some() { 0 } else { amount },
        prevented,
        hit_points: 1,
    }
}

#[test]
fn a_leader_below_the_trigger_is_healed() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 10, 100, 3);
    assert!(healed(&rig.step(10, &[], &q)));
}

#[test]
fn a_leader_whose_damage_is_prevented_is_not_healed() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 1, 9, 3);
    // A hit the minimum-hit-points flag absorbed: the leader cannot die.
    let absorbed = [damaged(9, rig.player, 7, Some(DamagePrevented::MinOneHp))];
    assert!(!healed(&rig.step(10, &absorbed, &q)));
    // Still guarded later, with no new event.
    assert!(!healed(&rig.step(400, &[], &q)));
}

#[test]
fn the_flag_guard_ends_when_the_module_changes() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 1, 9, 3);
    let absorbed = [
        damaged(9, rig.player, 7, Some(DamagePrevented::MinOneHp)),
        classic_refusal(),
    ];
    assert!(!healed(&rig.step(10, &absorbed, &q)));
    rig.module.module = "end_m01ab".to_string();
    assert!(healed(&rig.step(20, &[], &q)));
}

#[test]
fn the_guard_ends_when_the_creature_dies() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 1, 9, 3);
    let absorbed = [damaged(9, rig.player, 7, Some(DamagePrevented::MinOneHp))];
    assert!(!healed(&rig.step(10, &absorbed, &q)));
    let died = [died(19, rig.player)];
    assert!(healed(&rig.step(20, &died, &q)));
}

#[test]
fn the_last_healing_unit_is_kept_unless_the_leader_is_close_to_death() {
    let mut rig = Rig::new();
    // 30 of 100 is below the trigger, but only the reserve is left.
    let q = heal_results(rig.player, 30, 100, 1);
    assert!(!healed(&rig.step(10, &[], &q)));
    // 15 of 100 is under 20 percent: the reserve goes too.
    let q = heal_results(rig.player, 15, 100, 1);
    assert!(healed(&rig.step(400, &[], &q)));
    // With two units the first is spent at 30 of 100.
    let q = heal_results(rig.player, 30, 100, 2);
    assert!(healed(&rig.step(800, &[], &q)));
}

#[test]
fn a_big_recent_hit_raises_the_heal_trigger() {
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    // 65 of 100 is above the 35 percent floor: no reason to heal ...
    let q = heal_results(rig.player, 65, 100, 3);
    assert!(!healed(&rig.step(10, &[], &q)));
    // ... until a hit of 35 shows what one round can cost (twice that, 70).
    let hit = [damaged(19, rig.player, 35, None)];
    assert!(healed(&rig.step(20, &hit, &q)));
}

#[test]
fn a_big_hit_is_forgotten_after_a_while() {
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 65, 100, 3);
    let hit = [damaged(19, rig.player, 35, None)];
    assert!(healed(&rig.step(20, &hit, &q)));
    // 1,500 ticks later the same hit points are no cause for a heal.
    assert!(!healed(&rig.step(1700, &[], &q)));
}

#[test]
fn a_hostile_the_approach_failed_on_is_tried_again_after_a_while() {
    let mut rig = Rig::new();
    let far = EntityId::new(5, 0);
    rig.add(far, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![creature_affordance(far, 4000, true, false)],
    );
    let failed = [CoreEvent::AttackEnded {
        tick: Tick(9),
        action: ActionId(1),
        actor: rig.player,
        target: far,
        rounds: 0,
        reason: AttackEndReason::Unreachable,
    }];
    assert!(!has_attack(&rig.step(10, &failed, &q)));
    // Still within the wait.
    assert!(!has_attack(&rig.step(500, &[], &q)));
    // Past it, with nothing changed in the world: another try.
    assert!(has_attack(&rig.step(700, &[], &q)));
}

// ---- wearing what fits an empty slot ------------------------------------------------

use cotoroid_protocol::EquippedView;

fn pack_item(id: u32, slots: &[u8]) -> ItemView {
    ItemView {
        item: ItemId(id),
        base_item: 7,
        stack: 1,
        tag: "gear".to_string(),
        equip_slots: slots.iter().fold(0, |mask, s| mask | (1 << s)),
        usable: false,
        text: cotoroid_protocol::ItemText::default(),
    }
}

fn gear_results(
    player: EntityId,
    pack: Vec<ItemView>,
    worn: Vec<EquippedView>,
) -> Vec<QueryResult> {
    vec![
        status(player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(pack),
        QueryResult::Equipment(worn),
        QueryResult::Journal(Vec::new()),
    ]
}

fn equip_slot(dec: &Decision) -> Option<u8> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::Equip { slot, .. } => Some(*slot),
        _ => None,
    })
}

#[test]
fn an_item_for_an_empty_slot_is_worn() {
    let mut rig = Rig::new();
    // An implant (slot 9) and a belt (slot 10); nothing is worn.
    let q = gear_results(
        rig.player,
        vec![pack_item(31, &[9]), pack_item(32, &[10])],
        Vec::new(),
    );
    let first = rig.step(10, &[], &q);
    assert_eq!(equip_slot(&first), Some(9));
    assert_eq!(first.reasons[0].code, "equip_empty_slot");
    // The belt follows (the implant was tried and is not repeated).
    assert_eq!(equip_slot(&rig.step(11, &[], &q)), Some(10));
    assert_eq!(equip_slot(&rig.step(12, &[], &q)), None);
}

#[test]
fn an_occupied_slot_is_left_alone() {
    let mut rig = Rig::new();
    let q = gear_results(
        rig.player,
        vec![pack_item(31, &[9]), pack_item(33, &[9])],
        vec![EquippedView {
            slot: 9,
            item: pack_item(30, &[9]),
        }],
    );
    assert_eq!(equip_slot(&rig.step(10, &[], &q)), None);
}

#[test]
fn a_second_weapon_is_not_put_in_the_off_hand() {
    let mut rig = Rig::new();
    // A pistol that fits either hand, a main-hand weapon already worn.
    let q = gear_results(
        rig.player,
        vec![pack_item(40, &[4, 5])],
        vec![EquippedView {
            slot: 4,
            item: pack_item(41, &[4, 5]),
        }],
    );
    assert_eq!(equip_slot(&rig.step(10, &[], &q)), None);
}

// ---- the first fight in `end_m01ab` ------------------------------------

use cotoroid_protocol::{ActionId as ActId, EquipmentSlotOption, ReplyView};

const PISTOL: ItemId = ItemId(200);
const STIM: ItemId = ItemId(201);

fn foe_status(foe: EntityId, max_hp: i32) -> QueryResult {
    QueryResult::CharacterStatus(Some(CharacterStatusView {
        actor: foe,
        alive: true,
        current_hp: max_hp,
        max_hp,
        pending_level: None,
        skills: BTreeMap::new(),
        current_action: None,
    }))
}

fn weapon_item(id: ItemId) -> ItemView {
    ItemView {
        item: id,
        base_item: 12,
        stack: 1,
        tag: "pistol".to_string(),
        equip_slots: (1 << 4) | (1 << 5),
        usable: false,
        text: cotoroid_protocol::ItemText::default(),
    }
}

fn weapon_options(id: ItemId, comparison: i32) -> QueryResult {
    QueryResult::ItemOptions(Some(ItemOptionsView {
        item: id,
        activation_power: None,
        raw_talent_category: None,
        use_category: ItemUseCategory::Unknown,
        legal_target_kinds: LegalTargetKinds {
            self_target: false,
            creature: false,
            placeable: false,
            door: false,
            item: false,
        },
        charges: None,
        stack_size: 1,
        equipment: vec![EquipmentSlotOption {
            slot: 4,
            legal: true,
            comparison: Some(comparison),
        }],
    }))
}

fn stim_options() -> QueryResult {
    QueryResult::ItemOptions(Some(ItemOptionsView {
        item: STIM,
        activation_power: Some(70),
        raw_talent_category: Some(6152),
        use_category: ItemUseCategory::Other,
        legal_target_kinds: LegalTargetKinds {
            self_target: true,
            creature: true,
            placeable: false,
            door: false,
            item: false,
        },
        charges: None,
        stack_size: 1,
        equipment: Vec::new(),
    }))
}

/// A rig with one hostile creature in sight (the distance is given with the
/// results).
fn foe_rig(_distance_mm: u64) -> (Rig, EntityId) {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    (rig, foe)
}

/// Adds a closed container in sight to the affordances: something else for the
/// bot to do than hunt.
fn with_container(mut q: Vec<QueryResult>, rig: &mut Rig) -> Vec<QueryResult> {
    let chest = EntityId::new(17, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    for r in &mut q {
        if let QueryResult::Affordances(affs) = r {
            affs.push(Affordance {
                target: chest,
                kind: EntityKind::Placeable,
                action: Some(DefaultAction::OpenContainer),
                distance_mm: 5000,
                in_range: false,
                line_of_sight: Some(true),
                hostile: None,
                open: Some(false),
                locked: Some(false),
                unavailable: None,
                extra: Vec::new(),
            });
        }
    }
    q
}

/// The results of a round in which the foe's hit points, the pack and the
/// worn gear are known.
fn fight_results(
    rig: &Rig,
    foe: EntityId,
    max_hp: i32,
    distance_mm: u64,
    pack: Vec<ItemView>,
    extra: Vec<QueryResult>,
) -> Vec<QueryResult> {
    let mut q = vec![
        status(rig.player, None),
        QueryResult::Affordances(vec![creature_affordance(foe, distance_mm, true, true)]),
        QueryResult::Inventory(pack),
        QueryResult::Equipment(vec![EquippedView {
            slot: 4,
            item: pack_item(41, &[4, 5]),
        }]),
        QueryResult::Journal(Vec::new()),
        foe_status(foe, max_hp),
    ];
    q.extend(extra);
    q
}

#[test]
fn a_leader_below_70_percent_is_topped_up_while_no_fight_is_on() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 65, 100, 3);
    let dec = rig.step(10, &[], &q);
    assert!(healed(&dec));
}

#[test]
fn no_top_up_is_given_in_a_fight_or_above_70_percent() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 75, 100, 3);
    assert!(!healed(&rig.step(10, &[], &q)));
    // 65 of 100 is above the floor: in a fight no reason to heal yet.
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 65, 100, 3);
    assert!(!healed(&rig.step(400, &[], &q)));
}

#[test]
fn the_top_up_keeps_the_last_unit() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 65, 100, 1);
    assert!(!healed(&rig.step(10, &[], &q)));
}

#[test]
fn a_heal_order_stands_until_the_item_is_used_or_the_wait_is_over() {
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 10, 100, 3);
    assert!(healed(&rig.step(10, &[], &q)));
    // Thirty ticks later the order still stands: giving it again would
    // restart the wait behind the attack round.
    assert!(!healed(&rig.step(40, &[], &q)));
    assert!(!healed(&rig.step(300, &[], &q)));
    // The wait is over.
    assert!(healed(&rig.step(450, &[], &q)));
}

#[test]
fn a_fight_heals_below_half_the_hit_points_and_not_above_it() {
    // Policy v8: with no recent hit the trigger is the floor, half of the
    // maximum (it was 35 percent).
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 51, 100, 3);
    assert!(!healed(&rig.step(10, &[], &q)));
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 49, 100, 3);
    assert!(healed(&rig.step(10, &[], &q)));
}

#[test]
fn an_item_that_was_used_ends_the_wait_for_the_next_heal() {
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 10, 100, 3);
    assert!(healed(&rig.step(10, &[], &q)));
    let used = [CoreEvent::ItemUsed {
        tick: Tick(60),
        action: ActId(1),
        actor: rig.player,
        item: MEDPAC,
        base_item: 55,
        spell: 1,
        target: Some(rig.player),
        charges_left: 0,
        stack_left: 2,
        consumed: false,
    }];
    // Still low after the use: the next unit comes a round later (ADR-0047).
    assert!(!healed(&rig.step(70, &used, &q)));
    assert!(healed(&rig.step(70 + 180, &[], &q)));
}

#[test]
fn a_better_pack_weapon_is_wielded_against_a_tough_foe() {
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(
        &rig,
        foe,
        25,
        30_000,
        vec![weapon_item(PISTOL)],
        vec![weapon_options(PISTOL, 2)],
    );
    let dec = rig.step(2, &[], &q);
    assert_eq!(equip_slot(&dec), Some(4), "{:?}", dec.reasons);
    assert_eq!(dec.reasons[0].code, "equip_better_weapon");
    // Compared once: the weapon is not put on again.
    assert_eq!(equip_slot(&rig.step(3, &[], &q)), None);
}

#[test]
fn of_several_better_pack_weapons_the_highest_rated_is_wielded_once() {
    // Every comparison is against the weapon in hand when it was read: three
    // pack weapons that all rate above it must not be put on one after the
    // other (the last one would win); the highest rating is wielded.
    const LOW: ItemId = ItemId(210);
    const HIGH: ItemId = ItemId(211);
    const LAST: ItemId = ItemId(212);
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(
        &rig,
        foe,
        25,
        30_000,
        vec![weapon_item(LOW), weapon_item(HIGH), weapon_item(LAST)],
        vec![
            weapon_options(LOW, 1),
            weapon_options(HIGH, 5),
            weapon_options(LAST, 2),
        ],
    );
    let dec = rig.step(2, &[], &q);
    let equipped: Vec<ItemId> = dec
        .commands
        .iter()
        .filter_map(|c| match c {
            CoreCommand::Equip { item, .. } => Some(*item),
            _ => None,
        })
        .collect();
    assert_eq!(equipped, vec![HIGH], "{:?}", dec.reasons);
    // Compared once: none of the three is put on afterwards.
    assert_eq!(equip_slot(&rig.step(3, &[], &q)), None);
}

#[test]
fn a_weapon_the_comparison_rates_lower_is_left_in_the_pack() {
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(
        &rig,
        foe,
        25,
        30_000,
        vec![weapon_item(PISTOL)],
        vec![weapon_options(PISTOL, -1)],
    );
    assert_eq!(equip_slot(&rig.step(2, &[], &q)), None);
}

#[test]
fn the_weapon_stays_in_the_pack_against_light_foes() {
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(
        &rig,
        foe,
        12,
        30_000,
        vec![weapon_item(PISTOL)],
        vec![weapon_options(PISTOL, 2)],
    );
    let dec = rig.step(2, &[], &q);
    assert_eq!(equip_slot(&dec), None);
    // The light foe is fought where it stands.
    assert!(has_attack(&dec), "{:?}", dec.reasons);
}

#[test]
fn a_tough_far_foe_that_is_not_fighting_is_not_woken_from_afar() {
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(&rig, foe, 25, 30_000, Vec::new(), Vec::new());
    let q = with_container(q, &mut rig);
    let dec = rig.step(2, &[], &q);
    assert!(!has_attack(&dec));
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
}

#[test]
fn a_tough_foe_is_fought_when_it_is_close() {
    let (mut rig, foe) = foe_rig(8_000);
    let q = fight_results(&rig, foe, 25, 8_000, Vec::new(), Vec::new());
    let q = with_container(q, &mut rig);
    assert!(has_attack(&rig.step(2, &[], &q)));
}

#[test]
fn a_tough_foe_is_fought_when_its_combat_flag_is_up() {
    let (mut rig, foe) = foe_rig(30_000);
    let idx = rig
        .snapshot
        .entities
        .iter()
        .position(|e| e.id == foe)
        .expect("foe in the snapshot");
    rig.snapshot.entities[idx].in_combat = true;
    let q = fight_results(&rig, foe, 25, 30_000, Vec::new(), Vec::new());
    let q = with_container(q, &mut rig);
    assert!(has_attack(&rig.step(2, &[], &q)));
}

#[test]
fn a_tough_foe_is_fought_after_it_has_hurt_the_leader() {
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(&rig, foe, 25, 30_000, Vec::new(), Vec::new());
    let q = with_container(q, &mut rig);
    let hit = [CoreEvent::Damaged {
        tick: Tick(2),
        target: rig.player,
        source: Some(foe),
        cause: DamageCause::Effect,
        amount: 3,
        damage_type: 0,
        applied: 3,
        prevented: None,
        hit_points: 40,
    }];
    assert!(has_attack(&rig.step(3, &hit, &q)));
}

#[test]
fn a_tough_foe_left_alone_is_hunted_when_nothing_else_is_left() {
    let (mut rig, foe) = foe_rig(30_000);
    let q = fight_results(&rig, foe, 25, 30_000, Vec::new(), Vec::new());
    // No graph, no door, no container, nothing to explore: the foe is last.
    let dec = rig.step(2, &[], &q);
    assert!(has_attack(&dec), "{:?}", dec.reasons);
    assert_eq!(dec.reasons[0].code, "hunt_hostile");
}

#[test]
fn a_self_item_that_is_not_a_heal_is_used_before_a_tough_fight_once() {
    let (mut rig, foe) = foe_rig(30_000);
    let stim = ItemView {
        item: STIM,
        base_item: 53,
        stack: 1,
        tag: "stim".to_string(),
        equip_slots: 0,
        usable: true,
        text: cotoroid_protocol::ItemText::default(),
    };
    let q = fight_results(&rig, foe, 25, 30_000, vec![stim], vec![stim_options()]);
    let dec = rig.step(2, &[], &q);
    assert_eq!(dec.reasons[0].code, "use_self_item", "{:?}", dec.reasons);
    assert!(matches!(
        dec.commands.as_slice(),
        [CoreCommand::UseItem { item, target, .. }] if *item == STIM && *target == rig.player
    ));
    let again = rig.step(3, &[], &q);
    assert_ne!(again.reasons[0].code, "use_self_item");
}

#[test]
fn a_self_item_is_not_used_against_light_foes() {
    let (mut rig, foe) = foe_rig(30_000);
    let stim = ItemView {
        item: STIM,
        base_item: 53,
        stack: 1,
        tag: "stim".to_string(),
        equip_slots: 0,
        usable: true,
        text: cotoroid_protocol::ItemText::default(),
    };
    let q = fight_results(&rig, foe, 12, 30_000, vec![stim], vec![stim_options()]);
    let dec = rig.step(2, &[], &q);
    assert_ne!(dec.reasons[0].code, "use_self_item");
}

// ---- a conversation that ended early ------------------------------------------------

fn menu_snapshot(player: EntityId, npc: EntityId, replies: &[u32]) -> WorldSnapshot {
    let mut snapshot = snapshot_of(player);
    snapshot
        .entities
        .push(entity_view(npc, EntityKind::Creature, None));
    snapshot.dialogue = Some(DialogueView {
        conversation: ConversationId(1),
        kind: DialogueKind::Computer,
        owner: ScriptObject::Entity(npc),
        speaker: Some(npc),
        listener: Some(player),
        node: DialogueNodeId(3),
        entry: 0,
        text: DialogueText::default(),
        voice_resref: None,
        lip_resrefs: Vec::new(),
        replies: replies
            .iter()
            .enumerate()
            .map(|(i, r)| ReplyView {
                index: u32::try_from(i).unwrap_or(0),
                reply: *r,
                text: DialogueText::default(),
                exhausted: false,
            })
            .collect(),
        phase: DialoguePhase::AwaitingReply,
        paused: false,
        skippable: true,
        staging: None,
        active_camera: None,
        hides_held_items: false,
        hides_head_gear: false,
    });
    snapshot
}

fn talk_affordance(target: EntityId) -> Affordance {
    let mut aff = creature_affordance(target, 3000, false, true);
    aff.action = Some(DefaultAction::Talk);
    aff
}

fn menu_identity() -> Vec<QueryResult> {
    menu_identity_of(1)
}

fn menu_identity_of(conversation: u64) -> Vec<QueryResult> {
    vec![QueryResult::DialogueIdentity(Some(DialogueIdentityView {
        resref: "test_menu".to_string(),
        entry: 0,
        conversation_id: ConversationId(conversation),
    }))]
}

fn ended(tick: u64) -> CoreEvent {
    CoreEvent::DialogueEnded {
        tick: Tick(tick),
        conversation: ConversationId(1),
        reason: DialogueEndReason::Finished,
    }
}

#[test]
fn a_conversation_that_ended_with_untried_replies_is_started_again() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3, 7]);
    let first = rig.step(10, &[], &menu_identity());
    assert_eq!(first.reasons[0].code, "select_dialogue_reply");
    // The conversation ends after that reply.
    rig.snapshot = snapshot_of(rig.player);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(rig.player, vec![talk_affordance(npc)]);
    let dec = rig.step(20, &[ended(19)], &q);
    assert_eq!(dec.reasons[0].code, "talk_npc", "{:?}", dec.reasons);
    // The second menu offers the same replies; the one tried goes last.
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3, 7]);
    let second = rig.step(30, &[], &menu_identity());
    assert_eq!(
        second.commands,
        vec![CoreCommand::SelectReply {
            actor: rig.player,
            node: DialogueNodeId(3),
            reply: 1,
        }]
    );
}

#[test]
fn a_conversation_whose_replies_were_all_tried_is_not_started_again() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0]);
    let _ = rig.step(10, &[], &menu_identity());
    rig.snapshot = snapshot_of(rig.player);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(rig.player, vec![talk_affordance(npc)]);
    let dec = rig.step(20, &[ended(19)], &q);
    assert_ne!(dec.reasons[0].code, "talk_npc", "{:?}", dec.reasons);
}

#[test]
fn a_conversation_resref_is_not_remembered_across_modules() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 1]);
    let _ = rig.step(10, &[], &menu_identity());
    // The next module numbers its conversations from 1 again: the identity
    // has to be asked for again.
    rig.module.module = "end_m01ab".to_string();
    let dec = rig.step(20, &[], &[]);
    assert_eq!(dec.queries, vec![Query::DialogueIdentity]);
}

// ---- leaving a fight to an ally, and trying an unreachable target again -------------

fn chest_affordance(chest: EntityId) -> Affordance {
    Affordance {
        target: chest,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::OpenContainer),
        distance_mm: 5000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    }
}

/// (route-v49) No container is opened while a creature that hit the leader
/// lately is alive, even when it is not in the hostile list (the Sith
/// governor dropped out of it for a moment and the leader went looting
/// mid-fight); once it is dead the loot is taken, combat flag or not.
#[test]
fn no_container_is_opened_while_the_leaders_attacker_lives() {
    let mut rig = Rig::new();
    let chest = EntityId::new(17, 0);
    let foe = EntityId::new(8, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    rig.add(foe, EntityKind::Creature, None);
    let q = results(rig.player, vec![chest_affordance(chest)]);
    let me = rig
        .snapshot
        .entities
        .iter()
        .position(|e| e.id == rig.player)
        .expect("player");
    rig.snapshot.entities[me].in_combat = true;
    let hit = [CoreEvent::Damaged {
        tick: Tick(9),
        target: rig.player,
        source: Some(foe),
        cause: DamageCause::Effect,
        amount: 2,
        damage_type: 0,
        applied: 2,
        prevented: None,
        hit_points: 40,
    }];
    let dec = rig.step(10, &hit, &q);
    assert_ne!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
    let them = rig
        .snapshot
        .entities
        .iter()
        .position(|e| e.id == foe)
        .expect("foe");
    rig.snapshot.entities[them].dead = true;
    let dec = rig.step(11, &[], &q);
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
}

/// The leader's own bolt, sent back by a deflection, names the leader as its
/// source: it is nobody to fight.
#[test]
fn a_bolt_sent_back_at_the_leader_does_not_keep_the_containers_shut() {
    let mut rig = Rig::new();
    let chest = EntityId::new(17, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    let q = results(rig.player, vec![chest_affordance(chest)]);
    let hit = [CoreEvent::Damaged {
        tick: Tick(9),
        target: rig.player,
        source: Some(rig.player),
        cause: DamageCause::Attack(ActionId(1)),
        amount: 2,
        damage_type: 0,
        applied: 2,
        prevented: None,
        hit_points: 40,
    }];
    let dec = rig.step(10, &hit, &q);
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
}

#[test]
fn an_unreachable_container_is_tried_again_once_a_door_opens_not_after_a_death() {
    let mut rig = Rig::new();
    let chest = EntityId::new(17, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    let foe = EntityId::new(30, 0);
    rig.add(foe, EntityKind::Creature, None);
    let door = EntityId::new(31, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(rig.player, vec![chest_affordance(chest)]);
    let first = rig.step(10, &[], &q);
    assert_eq!(first.reasons[0].code, "open_container");
    let failed = [CoreEvent::InteractionFailed {
        tick: Tick(19),
        action: ActionId(2),
        actor: rig.player,
        target: chest,
        reason: cotoroid_protocol::InteractionFailure::Unreachable,
    }];
    // Given up on while nothing changes ...
    let second = rig.step(20, &failed, &q);
    assert_ne!(second.reasons[0].code, "open_container");
    assert_ne!(rig.step(30, &[], &q).reasons[0].code, "open_container");
    // ... and after a death (route-v52: foes that respawn made it loop) ...
    let at = |rig: &Rig, id| {
        rig.snapshot
            .entities
            .iter()
            .position(|e| e.id == id)
            .unwrap()
    };
    let i = at(&rig, foe);
    rig.snapshot.entities[i].dead = true;
    let dec = rig.step(40, &[died(39, foe)], &q);
    assert_ne!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
    // ... but tried again once a door opens: a way may be open now.
    let i = at(&rig, door);
    rig.snapshot.entities[i].open = Some(true);
    let dec = rig.step(50, &[], &q);
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
}

/// A friendly creature outside the party that is fighting.
fn ally_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = Rig::new();
    let ally = EntityId::new(7, 0);
    let foe = EntityId::new(5, 0);
    rig.add(ally, EntityKind::Creature, None);
    rig.add(foe, EntityKind::Creature, None);
    let idx = rig
        .snapshot
        .entities
        .iter()
        .position(|e| e.id == ally)
        .expect("ally in the snapshot");
    rig.snapshot.entities[idx].in_combat = true;
    (rig, ally, foe)
}

#[test]
fn the_leader_waits_while_an_ally_fights_enemies_that_have_not_come() {
    let (mut rig, ally, foe) = ally_rig();
    let q = results(
        rig.player,
        vec![
            talk_affordance(ally),
            creature_affordance(foe, 9_000, true, true),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.commands, vec![CoreCommand::Wait]);
    assert_eq!(dec.reasons[0].code, "ally_fights");
}

#[test]
fn an_enemy_that_is_close_or_has_hit_the_leader_is_fought_even_so() {
    let (mut rig, ally, foe) = ally_rig();
    let q = results(
        rig.player,
        vec![
            talk_affordance(ally),
            creature_affordance(foe, 3_000, true, true),
        ],
    );
    assert!(has_attack(&rig.step(10, &[], &q)));

    let (mut rig, ally, foe) = ally_rig();
    let q = results(
        rig.player,
        vec![
            talk_affordance(ally),
            creature_affordance(foe, 9_000, true, true),
        ],
    );
    let hit = [CoreEvent::Damaged {
        tick: Tick(9),
        target: rig.player,
        source: Some(foe),
        cause: DamageCause::Effect,
        amount: 2,
        damage_type: 0,
        applied: 2,
        prevented: None,
        hit_points: 40,
    }];
    assert!(has_attack(&rig.step(10, &hit, &q)));
}

#[test]
fn the_wait_for_an_ally_ends_after_its_budget() {
    let (mut rig, ally, foe) = ally_rig();
    let q = results(
        rig.player,
        vec![
            talk_affordance(ally),
            creature_affordance(foe, 9_000, true, true),
        ],
    );
    let mut waited = 0;
    let mut attacked = false;
    for tick in 0..3_000 {
        let dec = rig.step(tick, &[], &q);
        if dec.reasons[0].code == "ally_fights" {
            waited += 1;
        }
        attacked |= has_attack(&dec);
    }
    assert!((1..=1_600).contains(&waited), "waited {waited} ticks");
    // After the budget the enemy is fought again.
    assert!(attacked);
}

#[test]
fn a_creature_just_talked_to_gets_time_to_act_when_an_enemy_stands_near() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    let foe = EntityId::new(5, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3]);
    rig.snapshot
        .entities
        .push(entity_view(foe, EntityKind::Creature, None));
    let _ = rig.step(10, &[], &menu_identity());
    // The conversation ends; an enemy stands 9 m away and is not fighting.
    rig.snapshot = snapshot_of(rig.player);
    rig.add(npc, EntityKind::Creature, None);
    rig.add(foe, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![
            talk_affordance(npc),
            creature_affordance(foe, 9_000, true, true),
        ],
    );
    let dec = rig.step(20, &[ended(19)], &q);
    assert_eq!(dec.reasons[0].code, "ally_fights", "{:?}", dec.reasons);
    // Past the grace the enemy is fought.
    let dec = rig.step(1_000, &[], &q);
    assert!(has_attack(&dec), "{:?}", dec.reasons);
}

/// (route-v49) The creature just talked to that hurts the party is fought:
/// it is not an ally to be left to its fight (the Sith governor). Turning
/// hostile alone does not end the grace.
#[test]
fn a_creature_that_hurts_the_party_after_its_talk_gets_no_grace() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3]);
    let _ = rig.step(10, &[], &menu_identity());
    rig.snapshot = snapshot_of(rig.player);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 9_000, true, true)],
    );
    let dec = rig.step(20, &[ended(19)], &q);
    assert_eq!(dec.reasons[0].code, "ally_fights", "{:?}", dec.reasons);
    let hit = [CoreEvent::Damaged {
        tick: Tick(20),
        target: rig.player,
        source: Some(npc),
        cause: DamageCause::Effect,
        amount: 2,
        damage_type: 0,
        applied: 2,
        prevented: None,
        hit_points: 40,
    }];
    let dec = rig.step(21, &hit, &q);
    assert_ne!(dec.reasons[0].code, "ally_fights", "{:?}", dec.reasons);
    assert!(has_attack(&dec), "{:?}", dec.reasons);
}

#[test]
fn a_conversation_with_nobody_near_gives_no_grace() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3]);
    let _ = rig.step(10, &[], &menu_identity());
    rig.snapshot = snapshot_of(rig.player);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(rig.player, vec![talk_affordance(npc)]);
    let dec = rig.step(20, &[ended(19)], &q);
    assert_ne!(dec.reasons[0].code, "ally_fights", "{:?}", dec.reasons);
}

#[test]
fn a_better_weapon_is_wielded_with_no_foe_in_sight() {
    // Route-v45: before, a better weapon waited in the pack for a tough foe.
    let mut rig = Rig::new();
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![weapon_item(PISTOL)]),
        QueryResult::Equipment(vec![EquippedView {
            slot: 4,
            item: pack_item(41, &[4, 5]),
        }]),
        QueryResult::Journal(Vec::new()),
        weapon_options(PISTOL, 2),
    ];
    let dec = rig.step(2, &[], &q);
    assert_eq!(equip_slot(&dec), Some(4), "{:?}", dec.reasons);
    assert_eq!(dec.reasons[0].code, "equip_better_weapon");
    assert_eq!(equip_slot(&rig.step(3, &[], &q)), None);
}

/// (route-v190) The game's comparison can rate each of two weapons above the
/// other. The weapon put down for a better one is not taken back, or the
/// member trades the two for good and the run stalls.
#[test]
fn a_weapon_put_down_for_a_better_one_is_not_taken_back() {
    let mut rig = Rig::new();
    // Item tags keep their capitals; worn ones are compared in lowercase.
    let mut old = pack_item(41, &[4, 5]);
    old.tag = "W_Old_Blade".to_string();
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![weapon_item(PISTOL)]),
        QueryResult::Equipment(vec![EquippedView {
            slot: 4,
            item: old.clone(),
        }]),
        QueryResult::Journal(Vec::new()),
        weapon_options(PISTOL, 2),
    ];
    let dec = rig.step(2, &[], &q);
    assert_eq!(dec.reasons[0].code, "equip_better_weapon");
    // The pistol is in hand; the weapon put down rates above it as well.
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![old]),
        QueryResult::Equipment(vec![EquippedView {
            slot: 4,
            item: weapon_item(PISTOL),
        }]),
        QueryResult::Journal(Vec::new()),
        weapon_options(ItemId(41), 2),
    ];
    for tick in 3..8 {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(equip_slot(&dec), None, "{:?}", dec.reasons);
    }
}

// ---------------------------------------------------------------------------
// The reserve unit is spent while a tough foe lives
// ---------------------------------------------------------------------------

/// A tough foe in the world, its hit points known from a status query, and
/// the leader at `hp` of 100 with `stack` healing units.
fn tough_foe_heal_rig(foe_max_hp: i32, hp: i32, stack: u32) -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let mut q = heal_results(rig.player, hp, 100, stack);
    q.push(foe_status(foe, foe_max_hp));
    (rig, foe, q)
}

#[test]
fn the_last_unit_is_spent_while_a_tough_foe_is_alive() {
    // 30 of 100 is below the trigger. With a 25-hit-point foe about, the
    // reserve is not kept: the fight is here.
    let (mut rig, _foe, q) = tough_foe_heal_rig(25, 30, 1);
    assert!(healed(&rig.step(10, &[], &q)));
}

#[test]
fn the_reserve_is_kept_when_the_foe_is_light() {
    let (mut rig, _foe, q) = tough_foe_heal_rig(15, 30, 1);
    assert!(!healed(&rig.step(10, &[], &q)));
}

#[test]
fn the_reserve_comes_back_when_the_tough_foe_is_dead() {
    let (mut rig, foe, q) = tough_foe_heal_rig(25, 30, 1);
    // The foe's hit points are learned while it lives (a leader at 80 needs
    // no heal) ...
    let mut well = heal_results(rig.player, 80, 100, 1);
    well.push(foe_status(foe, 25));
    assert!(!healed(&rig.step(10, &[], &well)));
    // ... and the reserve holds again once it is dead.
    for e in &mut rig.snapshot.entities {
        if e.id == foe {
            e.dead = true;
        }
    }
    assert!(!healed(&rig.step(400, &[], &q)));
}

#[test]
fn a_tough_foe_does_not_lift_the_guard_of_the_minimum_hit_points_flag() {
    let (mut rig, _foe, q) = tough_foe_heal_rig(25, 30, 1);
    let absorbed = [damaged(9, rig.player, 7, Some(DamagePrevented::MinOneHp))];
    assert!(!healed(&rig.step(10, &absorbed, &q)));
}

#[test]
fn a_tough_foe_lets_the_top_up_spend_the_last_unit() {
    // 65 of 100, no fight on: the top-up of v4 left the last unit alone.
    let (mut rig, _foe, q) = tough_foe_heal_rig(25, 65, 1);
    assert!(healed(&rig.step(10, &[], &q)));
}

// ---- a lost attack order (policy v6) -------------------------------

/// Query results of a leader that shows `action` (or nothing) with a hostile
/// in sight.
fn fighting_results(
    player: EntityId,
    foe: EntityId,
    action: Option<CurrentActionView>,
) -> Vec<QueryResult> {
    vec![
        status_doing(player, None, action),
        QueryResult::Affordances(vec![creature_affordance(foe, 8000, true, true)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ]
}

fn attacking(foe: EntityId) -> CurrentActionView {
    CurrentActionView {
        action_id: ActionId(7),
        kind: ActionKind::Attack,
        phase: ActionPhase::Approaching,
        target: Some(ActionTargetView::Entity(foe)),
    }
}

#[test]
fn an_attack_order_that_shows_no_action_is_given_again() {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let first = rig.step(10, &[], &fighting_results(rig.player, foe, None));
    assert_eq!(first.commands, vec![attack(rig.player, foe)]);
    // The order shows as an action: it stands, however long.
    for tick in 11..40 {
        let dec = rig.step(
            tick,
            &[],
            &fighting_results(rig.player, foe, Some(attacking(foe))),
        );
        assert!(dec.commands.is_empty(), "tick {tick}: {:?}", dec.reasons);
    }
    // A heal with `Replace` took its place and was used: no action, same
    // target. Once the order is old enough it is given again.
    let mut again = None;
    for tick in 40..60 {
        let dec = rig.step(tick, &[], &fighting_results(rig.player, foe, None));
        if has_attack(&dec) {
            again = Some(tick);
            break;
        }
    }
    let tick = again.expect("the order was never given again");
    assert!(tick <= 50, "given again at {tick}");
}

#[test]
fn a_fresh_attack_order_is_not_repeated_before_it_shows() {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let first = rig.step(10, &[], &fighting_results(rig.player, foe, None));
    assert_eq!(first.commands, vec![attack(rig.player, foe)]);
    // The next observations still show nothing for a moment: no second order
    // within the first few.
    for tick in 11..13 {
        let dec = rig.step(tick, &[], &fighting_results(rig.player, foe, None));
        assert!(!has_attack(&dec), "tick {tick}");
    }
}

#[test]
fn an_attack_order_given_again_keeps_its_age_for_the_hunt_timer() {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    rig.step(10, &[], &fighting_results(rig.player, foe, None));
    let mut order_ticks = Vec::new();
    // A target that never shows an action: orders repeat, but the age is kept,
    // so the limit of 3,000 observations still marks the target unreachable
    // and the orders stop for a while.
    for tick in 11..3_300 {
        let dec = rig.step(tick, &[], &fighting_results(rig.player, foe, None));
        if has_attack(&dec) {
            order_ticks.push(tick);
        }
    }
    assert!(order_ticks.len() > 1, "never repeated");
    let last = order_ticks.last().copied().unwrap_or(0);
    assert!(
        (3_000..3_100).contains(&last),
        "the hunt timer ends the orders near observation 3,000, not at {last}"
    );
}

// ---- policy v7, healing units held in far modules ----

use cotoroid_playtest::route_policy::compute_module_hops;

/// A chain of modules `m_a -> m_b -> m_c -> m_d` through a door object, a
/// transition and a `Leads` edge each, plus a side module `m_x` that leads
/// nowhere.
fn module_chain() -> PlotGraph {
    let mut graph = PlotGraph::new("test");
    let names = ["m_a", "m_b", "m_c", "m_d"];
    let mut modules = Vec::new();
    for name in names {
        modules.push(graph.node(NodeKind::Module, &format!("module:{name}")));
    }
    graph.node(NodeKind::Module, "module:m_x");
    for (i, name) in names.iter().take(3).enumerate() {
        let door = graph.node(NodeKind::Object, &format!("obj:{name}/door#0"));
        let transition = graph.node(NodeKind::Transition, &format!("transition:{name}/door#0"));
        graph.edge(modules[i], EdgeKind::Contains, door, "");
        graph.edge(door, EdgeKind::Transition, transition, "");
        graph.edge(transition, EdgeKind::Leads, modules[i + 1], "");
    }
    graph
}

#[test]
fn module_hops_count_the_module_changes_to_the_destination() {
    let hops = compute_module_hops(&module_chain(), "m_d");
    assert_eq!(hops.get("m_d"), Some(&0));
    assert_eq!(hops.get("m_c"), Some(&1));
    assert_eq!(hops.get("m_b"), Some(&2));
    assert_eq!(hops.get("m_a"), Some(&3));
    // A module that cannot reach the destination, and a destination the graph
    // does not know, give no distance.
    assert_eq!(hops.get("m_x"), None);
    assert!(compute_module_hops(&module_chain(), "m_nowhere").is_empty());
}

/// A rig for the module `module` of [`module_chain`], aiming at `m_d`.
fn chain_rig(module: &str) -> Rig {
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new("m_d");
    rig.graph = module_chain();
    rig.module.module = module.to_string();
    rig
}

#[test]
fn healing_units_are_held_in_a_module_far_from_the_destination() {
    // Three module changes away: the leader at 1 of 18 is not healed, however
    // long it waits (the units are for the modules near the destination).
    let mut rig = chain_rig("m_a");
    let q = heal_results(rig.player, 1, 18, 3);
    for tick in [10, 400, 800, 3_000] {
        assert!(!healed(&rig.step(tick, &[], &q)), "tick {tick}");
    }
    // Two changes away is not held: the last modules before the destination
    // (the stage with the first real fight) spend them.
    let mut rig = chain_rig("m_b");
    assert!(healed(&rig.step(10, &[], &q)));
}

#[test]
fn healing_units_are_spent_near_the_destination() {
    let q = |rig: &Rig| heal_results(rig.player, 1, 18, 3);
    let mut rig = chain_rig("m_c");
    assert!(healed(&rig.step(10, &[], &q(&rig))));
    let mut rig = chain_rig("m_d");
    assert!(healed(&rig.step(10, &[], &q(&rig))));
}

#[test]
fn a_module_the_graph_does_not_place_is_not_held() {
    // Synthetic runs and unknown modules keep the old rule.
    let mut rig = chain_rig("m_x");
    let q = heal_results(rig.player, 1, 18, 3);
    assert!(healed(&rig.step(10, &[], &q)));
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 1, 18, 3);
    assert!(healed(&rig.step(10, &[], &q)));
}

// ---- the mechanics a player uses (policy v9) ----------------------------

use cotoroid_protocol::{
    AttackRefusal, CommandId, CommandOutcome, PolygonView, RejectReason, TakeRefusal, TrapView,
};

fn mode_refused(tick: u64) -> CoreEvent {
    CoreEvent::CommandResult {
        tick: Tick(tick),
        id: CommandId(tick),
        outcome: CommandOutcome::Rejected(RejectReason::CannotAttack(
            AttackRefusal::ModeUnavailable,
        )),
    }
}

fn mode_of(dec: &Decision) -> Option<AttackMode> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::ModeAttack { mode, .. } => Some(*mode),
        _ => None,
    })
}

#[test]
fn a_refused_attack_mode_is_not_tried_again() {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let q = fighting_results(rig.player, foe, None);
    assert_eq!(mode_of(&rig.step(10, &[], &q)), Some(AttackMode::RapidShot));
    // The core refused it (no rank, or a melee weapon): the next mode of the
    // list, and the refusal does not mark the foe as unreachable.
    let second = rig.step(11, &[mode_refused(11)], &q);
    assert_eq!(mode_of(&second), Some(AttackMode::Flurry), "{second:?}");
    let third = rig.step(12, &[mode_refused(12)], &q);
    assert_eq!(mode_of(&third), Some(AttackMode::PowerBlast));
}

/// A preview of one round of `actor` on `target`: `hit` per cent, hits of
/// 2..8, `attacks` swings.
fn preview(
    actor: EntityId,
    target: EntityId,
    mode: Option<AttackMode>,
    hit: u32,
    attacks: u32,
) -> QueryResult {
    use cotoroid_protocol::{AttackPreviewView, DamageRange};
    QueryResult::AttackPreview(Ok(AttackPreviewView {
        actor,
        target,
        mode,
        ranged: false,
        hit_percent: hit,
        attack_bonus: 0,
        defence: 10,
        needed_roll: 10,
        miss_percent: 0,
        assured: false,
        deflected: false,
        damage: DamageRange { min: 2, max: 8 },
        threat_from: 20,
        critical_multiplier: 2,
        critical_damage: DamageRange { min: 4, max: 16 },
        critical_percent: 0,
        attacks,
        terms: Vec::new(),
    }))
}

/// (route-v49) A mode is used only when the core's previews say a round of
/// it deals more than a plain round: two swings at 25 per cent lose to one
/// at 65, two at 50 beat it.
#[test]
fn an_attack_mode_is_used_only_when_it_pays() {
    for (with_mode, expected) in [(25, None), (50, Some(AttackMode::RapidShot))] {
        let mut rig = Rig::new();
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        let mut q = fighting_results(rig.player, foe, None);
        q.push(preview(
            rig.player,
            foe,
            Some(AttackMode::RapidShot),
            with_mode,
            2,
        ));
        q.push(preview(rig.player, foe, None, 65, 1));
        let dec = rig.step(10, &[], &q);
        assert_eq!(mode_of(&dec), expected, "{with_mode}: {:?}", dec.commands);
        if expected.is_none() {
            assert!(
                matches!(dec.commands.first(), Some(CoreCommand::Attack { .. })),
                "{:?}",
                dec.commands
            );
        }
    }
}

/// (route-v130) A long duel is not given up as a foe out of reach while the
/// rounds go on; an attack order without a single round is.
#[test]
fn a_long_duel_is_not_given_up() {
    for rounds in [true, false] {
        let mut rig = Rig::new();
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        let q = fighting_results(rig.player, foe, None);
        assert!(has_attack(&rig.step(10, &[], &q)));
        let busy = fighting_results(rig.player, foe, Some(attacking(foe)));
        let mut given_up = false;
        for tick in 11..4_000_u64 {
            let mut events = Vec::new();
            if rounds && tick % 180 == 0 {
                events.push(round_visual(tick, rig.player, foe));
            }
            let dec = rig.step(tick, &events, &busy);
            given_up |= dec.goal.as_ref().is_none_or(|g| g.entity_id != Some(foe));
        }
        assert_eq!(given_up, !rounds, "rounds {rounds}");
    }
}

fn round_visual(tick: u64, attacker: EntityId, target: EntityId) -> CoreEvent {
    CoreEvent::CombatRoundVisual {
        tick: Tick(tick),
        action: ActId(4),
        attacker,
        target,
        round: 1,
        attacker_wield: 2,
        defender_wield: 1,
        attack_clip: "a".into(),
        attack_ticks: 90,
        hit_tick: Tick(tick + 50),
        reaction: None,
        skipped_reaction_reason: None,
        paired: false,
    }
}

/// (route-v130) A mode that lowers the attacker's own defence has to deal
/// clearly more when the leader fights alone; companions share the blows, and
/// a mode that gives no defence up needs no more than a gain.
#[test]
fn a_mode_that_opens_the_own_defence_must_be_worth_it() {
    let strike = AttackMode::CriticalStrike;
    for (mode, with_mode, companions, used) in [
        (strike, 60, 0, false),
        (strike, 80, 0, true),
        (strike, 60, 2, true),
        (AttackMode::PowerAttack, 55, 0, true),
    ] {
        let mut rig = Rig::new();
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        rig.snapshot.control.party = vec![rig.player];
        for i in 0..companions {
            let friend = EntityId::new(20 + i, 0);
            rig.add(friend, EntityKind::Creature, None);
            rig.snapshot.control.party.push(friend);
        }
        let mut q = fighting_results(rig.player, foe, None);
        q.push(preview(rig.player, foe, Some(mode), with_mode, 1));
        q.push(preview(rig.player, foe, None, 50, 1));
        // The modes before it on the list are refused one after the other.
        let mut dec = rig.step(10, &[], &q);
        let mut tick = 11;
        while mode_of(&dec).is_some_and(|m| m != mode) {
            dec = rig.step(tick, &[mode_refused(tick)], &q);
            tick += 1;
            assert!(tick < 20, "{dec:?}");
        }
        assert_eq!(
            mode_of(&dec) == Some(mode),
            used,
            "{mode:?} {with_mode} {companions}: {dec:?}"
        );
    }
}

/// (route-v91) A mode lasts one round: while the leader fights on, the next
/// one goes on the order list, once a round, when the previews say it pays.
#[test]
fn the_next_rounds_mode_is_ordered_while_the_leader_fights() {
    for (with_mode, pays) in [(50, true), (25, false)] {
        let mut rig = Rig::new();
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        let mut q = fighting_results(rig.player, foe, Some(attacking(foe)));
        q.push(preview(
            rig.player,
            foe,
            Some(AttackMode::RapidShot),
            with_mode,
            2,
        ));
        q.push(preview(rig.player, foe, None, 65, 1));
        let orders: Vec<u64> = (10..400)
            .filter(|t| {
                let dec = rig.step(*t, &[], &q);
                dec.commands.iter().any(|c| {
                    matches!(
                        c,
                        CoreCommand::ModeAttack { mode: AttackMode::RapidShot, queue: QueueMode::Order, target, .. }
                            if *target == foe
                    )
                })
            })
            .collect();
        let expected: &[u64] = if pays { &[10, 190, 370] } else { &[] };
        assert_eq!(orders, expected, "{with_mode}");
    }
}

#[test]
fn a_leader_with_no_mode_at_all_attacks_plainly() {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let q = fighting_results(rig.player, foe, None);
    let mut dec = rig.step(10, &[], &q);
    for tick in 11..20 {
        if matches!(dec.commands.first(), Some(CoreCommand::Attack { .. })) {
            break;
        }
        dec = rig.step(tick, &[mode_refused(tick)], &q);
    }
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Attack {
            actor: rig.player,
            target: foe,
            queue: QueueMode::Replace,
        }]
    );
}

#[test]
fn a_new_weapon_makes_the_refused_modes_worth_trying_again() {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let q = fighting_results(rig.player, foe, None);
    rig.step(10, &[], &q);
    rig.step(11, &[mode_refused(11)], &q);
    let swapped = CoreEvent::ItemEquipped {
        tick: Tick(12),
        owner: rig.player,
        item: ItemId(5),
        slot: 4,
        displaced: None,
    };
    // The second mode is refused in the same step the weapon changes: the
    // list starts again.
    let dec = rig.step(12, &[mode_refused(12), swapped], &q);
    assert_eq!(mode_of(&dec), Some(AttackMode::RapidShot), "{dec:?}");
}

const GRENADE: ItemId = ItemId(300);

fn grenade_pack(known: bool) -> Vec<QueryResult> {
    let mut v = vec![QueryResult::Inventory(vec![ItemView {
        item: GRENADE,
        base_item: 9,
        stack: 2,
        tag: "grenade".to_string(),
        equip_slots: 0,
        usable: true,
        text: cotoroid_protocol::ItemText::default(),
    }])];
    if known {
        v.push(QueryResult::ItemOptions(Some(ItemOptionsView {
            item: GRENADE,
            activation_power: Some(90),
            raw_talent_category: Some(1),
            use_category: ItemUseCategory::Other,
            legal_target_kinds: LegalTargetKinds {
                self_target: false,
                creature: true,
                placeable: false,
                door: false,
                item: false,
            },
            charges: None,
            stack_size: 2,
            equipment: Vec::new(),
        })));
    }
    v
}

/// A leader at the origin and hostiles at the given places (index, x, y in
/// millimetres), all in sight, with the pack of `grenade_pack`.
fn grenade_rig(foes: &[(u32, i64, i64)], known: bool) -> (Rig, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let mut affs = Vec::new();
    for &(index, x, y) in foes {
        let id = EntityId::new(index, 0);
        rig.add(id, EntityKind::Creature, None);
        if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == id) {
            e.position = Position::new(x, y, 0);
        }
        let distance = (x * x + y * y).isqrt().unsigned_abs();
        affs.push(creature_affordance(id, distance, true, true));
    }
    let mut q = vec![
        status(rig.player, None),
        QueryResult::Affordances(affs),
        QueryResult::Journal(Vec::new()),
    ];
    q.extend(grenade_pack(known));
    (rig, q)
}

fn thrown_at(dec: &Decision) -> Option<Position> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::UseItemAt { item, point, .. } if *item == GRENADE => Some(*point),
        _ => None,
    })
}

#[test]
fn a_group_in_sight_gets_a_grenade() {
    let (mut rig, q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 1000), (10, 10500, -1200)], true);
    let dec = rig.step(10, &[], &q);
    // Aimed at the floor in the middle of the group, not at a creature.
    assert_eq!(
        thrown_at(&dec),
        Some(Position::new(10_500, -66, 0)),
        "{dec:?}"
    );
    assert_eq!(dec.reasons[0].code, "throw_grenade");
    // One throw per cooldown: the next ticks attack instead.
    let hurt = [effect_damage(40, 12, rig.player)];
    assert_eq!(thrown_at(&rig.step(40, &hurt, &q)), None);
    assert!(thrown_at(&rig.step(200, &[], &q)).is_some());
}

fn effect_damage(tick: u64, amount: i32, source: EntityId) -> CoreEvent {
    CoreEvent::Damaged {
        tick: Tick(tick),
        target: EntityId::new(8, 0),
        source: Some(source),
        cause: cotoroid_protocol::DamageCause::Effect,
        amount,
        damage_type: 1,
        applied: amount,
        prevented: None,
        hit_points: 50,
    }
}

/// (route-v117) A throw takes a round of attacks: a grenade that did nothing
/// is not thrown again, nor one that did less than the leader's blows do, and
/// one that did more is.
#[test]
fn a_grenade_is_thrown_only_while_it_beats_a_round_of_attacks() {
    let foes = [(8, 10000, 0), (9, 11000, 1000), (10, 10500, -1200)];
    for (blast, blow, again) in [(0, 0, false), (12, 40, false), (60, 40, true)] {
        let (mut rig, q) = grenade_rig(&foes, true);
        let me = rig.player;
        assert!(thrown_at(&rig.step(10, &[], &q)).is_some());
        if blast > 0 {
            rig.step(40, &[effect_damage(40, blast, me)], &q);
        }
        for round in 0..3_u64 {
            let tick = 60 + round * 10;
            let mut hit = effect_damage(tick, blow, me);
            if let CoreEvent::Damaged { cause, .. } = &mut hit {
                *cause = cotoroid_protocol::DamageCause::Attack(ActId(4));
            }
            let visual = CoreEvent::CombatRoundVisual {
                tick: Tick(tick),
                action: ActId(4),
                attacker: me,
                target: EntityId::new(8, 0),
                round: 1,
                attacker_wield: 2,
                defender_wield: 1,
                attack_clip: "a".into(),
                attack_ticks: 90,
                hit_tick: Tick(tick + 50),
                reaction: None,
                skipped_reaction_reason: None,
                paired: false,
            };
            rig.step(tick, &[visual, hit], &q);
        }
        let dec = rig.step(200, &[], &q);
        assert_eq!(thrown_at(&dec).is_some(), again, "{blast} {blow}: {dec:?}");
    }
}

#[test]
fn a_single_hostile_gets_no_grenade() {
    let (mut rig, q) = grenade_rig(&[(8, 8000, 0)], true);
    assert_eq!(thrown_at(&rig.step(10, &[], &q)), None);
}

#[test]
fn hostiles_far_apart_get_no_grenade() {
    let (mut rig, q) = grenade_rig(&[(8, 10000, 0), (9, 10000, 9000)], true);
    assert_eq!(thrown_at(&rig.step(10, &[], &q)), None);
}

#[test]
fn a_group_around_the_leader_gets_no_grenade() {
    // Too close: every blast that reaches both would reach the leader.
    let (mut rig, q) = grenade_rig(&[(8, 1500, 0), (9, -1500, 500)], true);
    assert_eq!(thrown_at(&rig.step(10, &[], &q)), None);
}

#[test]
fn a_group_around_a_party_member_gets_no_grenade() {
    let (mut rig, q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 1000)], true);
    let mate = EntityId::new(3, 0);
    rig.add(mate, EntityKind::Creature, None);
    if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == mate) {
        e.position = Position::new(10500, 500, 0);
    }
    rig.snapshot.control.party.push(mate);
    assert_eq!(thrown_at(&rig.step(10, &[], &q)), None);
}

#[test]
fn the_pack_items_are_read_once_before_a_grenade_is_thrown() {
    let (mut rig, q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 1000), (10, 10500, -500)], false);
    let first = rig.step(10, &[], &q);
    assert_eq!(first.reasons[0].code, "query_grenade_options");
    assert_eq!(first.queries.len(), 1);
    // Asked once: an unanswered item is not asked again (no endless queries).
    let second = rig.step(11, &[], &q);
    assert_ne!(second.reasons[0].code, "query_grenade_options");
}

#[test]
fn an_options_answer_that_arrives_alone_makes_no_stray_command() {
    let (mut rig, _q) = grenade_rig(&[(8, 8000, 0)], false);
    let alone = vec![grenade_pack(true).remove(1)];
    let dec = rig.step(10, &[], &alone);
    assert!(dec.commands.is_empty(), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "item_options_read");
}

const ARMOR: ItemId = ItemId(310);

fn armor_results(rig: &Rig, legal: bool, comparison: i32, known: bool) -> Vec<QueryResult> {
    let mut q = vec![
        status(rig.player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![pack_item(ARMOR.0, &[1])]),
        QueryResult::Equipment(vec![
            EquippedView {
                slot: 1,
                item: pack_item(41, &[1]),
            },
            EquippedView {
                slot: 4,
                item: pack_item(42, &[4, 5]),
            },
        ]),
        QueryResult::Journal(Vec::new()),
    ];
    if known {
        q.push(QueryResult::ItemOptions(Some(ItemOptionsView {
            item: ARMOR,
            activation_power: None,
            raw_talent_category: None,
            use_category: ItemUseCategory::Unknown,
            legal_target_kinds: LegalTargetKinds {
                self_target: false,
                creature: false,
                placeable: false,
                door: false,
                item: false,
            },
            charges: None,
            stack_size: 1,
            equipment: vec![EquipmentSlotOption {
                slot: 1,
                legal,
                comparison: legal.then_some(comparison),
            }],
        })));
    }
    q
}

#[test]
fn a_pack_armour_that_rates_higher_is_put_on() {
    let mut rig = Rig::new();
    let unknown = armor_results(&rig, true, 3, false);
    let ask = rig.step(10, &[], &unknown);
    assert_eq!(ask.reasons[0].code, "query_armor_options");
    let known = armor_results(&rig, true, 3, true);
    let dec = rig.step(11, &[], &known);
    assert_eq!(equip_slot(&dec), Some(1), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "equip_better_armor");
}

#[test]
fn an_armour_the_leader_may_not_wear_is_left_in_the_pack() {
    let mut rig = Rig::new();
    let q = armor_results(&rig, false, 0, true);
    assert_eq!(equip_slot(&rig.step(10, &[], &q)), None);
}

#[test]
fn an_armour_that_rates_no_higher_is_left_in_the_pack_and_not_compared_twice() {
    let mut rig = Rig::new();
    let q = armor_results(&rig, true, 0, true);
    assert_eq!(equip_slot(&rig.step(10, &[], &q)), None);
    // Compared once: a later (higher) answer for the same item is not read.
    let better = armor_results(&rig, true, 5, true);
    assert_eq!(equip_slot(&rig.step(11, &[], &better)), None);
}

/// A companion at `hp` of 100 beside a leader at full strength, with
/// `stack` medpacs known.
fn companion_rig(hp: i32, stack: u32) -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let mate = EntityId::new(3, 0);
    rig.add(mate, EntityKind::Creature, None);
    rig.snapshot.control.party.push(mate);
    let mut q = heal_results(rig.player, 50, 50, stack);
    q.insert(
        1,
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: mate,
            alive: true,
            current_hp: hp,
            max_hp: 100,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
    );
    // The affordances of the leader, then those of the companion.
    q.push(QueryResult::Affordances(Vec::new()));
    (rig, mate, q)
}

fn healed_target(dec: &Decision) -> Option<EntityId> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::UseItem { target, .. } => Some(*target),
        _ => None,
    })
}

fn new_leader(dec: &Decision) -> Option<EntityId> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::SetLeader { actor } => Some(*actor),
        _ => None,
    })
}

/// (route-v48, ADR-0056 decision 17) A low companion is left to heal itself:
/// the leader neither aims a medpac at it (the core refuses one whose script
/// heals its user) nor hands it the lead.
#[test]
fn a_low_companion_is_left_to_heal_itself() {
    let (mut rig, _mate, q) = companion_rig(20, 3);
    for tick in [10, 11, 400] {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(healed_target(&dec), None, "{dec:?}");
        assert_eq!(new_leader(&dec), None, "{dec:?}");
    }
}

fn trap_rig(armed: bool) -> Rig {
    let mut rig = Rig::new();
    let trigger = EntityId::new(30, 0);
    rig.module.polygons.push(PolygonView {
        entity: trigger,
        points: vec![
            Position::new(10_000, 10_000, 0),
            Position::new(12_000, 10_000, 0),
            Position::new(12_000, 12_000, 0),
        ],
    });
    if armed {
        rig.snapshot.traps.push(TrapView {
            entity: trigger,
            base_type: 1,
            disarmable: true,
            laid: false,
        });
    }
    rig
}

fn moves(dec: &Decision) -> bool {
    dec.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::MoveIntent { .. }))
}

#[test]
fn a_trigger_is_explored_but_a_detected_trap_is_not_walked_into() {
    let mut rig = trap_rig(false);
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert!(moves(&dec), "{dec:?}");
    let mut rig = trap_rig(true);
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert!(!moves(&dec), "{dec:?}");
}

/// A body that still holds a pack (`OpenContainer` on a creature).
fn body_affordance(target: EntityId, distance_mm: u64, in_range: bool) -> Affordance {
    Affordance {
        target,
        kind: EntityKind::Creature,
        action: Some(DefaultAction::OpenContainer),
        distance_mm,
        in_range,
        line_of_sight: Some(true),
        hostile: Some(false),
        open: None,
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    }
}

#[test]
fn a_body_with_a_pack_is_opened_then_emptied_before_it_fades() {
    let mut rig = Rig::new();
    let body = EntityId::new(264, 0);
    rig.add(body, EntityKind::Creature, None);

    // Out of reach: the leader is sent to open it.
    let far = results(rig.player, vec![body_affordance(body, 6000, false)]);
    let dec = rig.step(10, &[], &far);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Interact {
            actor: rig.player,
            target: body,
            queue: QueueMode::Replace,
        }],
        "{:?}",
        dec.reasons
    );

    // Beside it, once the game reports it open: everything is taken.
    let near = results(rig.player, vec![body_affordance(body, 800, true)]);
    let opened = CoreEvent::ContainerOpened {
        tick: Tick(20),
        container: body,
        actor: rig.player,
        reopened: false,
        items: Vec::new(),
    };
    let dec = rig.step(20, &[opened], &near);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::TakeAll {
            actor: rig.player,
            container: body,
        }],
        "{:?}",
        dec.reasons
    );

    // Once taken from it is not visited again.
    let dec = rig.step(30, &[], &near);
    assert!(
        !dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Interact { target, .. } | CoreCommand::TakeAll { container: target, .. } if *target == body)),
        "{:?}",
        dec.commands
    );
}

#[test]
fn a_body_the_leader_never_reaches_is_left_after_three_tries() {
    let mut rig = Rig::new();
    let body = EntityId::new(264, 0);
    rig.add(body, EntityKind::Creature, None);
    let far = results(rig.player, vec![body_affordance(body, 6000, false)]);
    let opens = |dec: &Decision| {
        dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == body))
    };
    for tick in [10, 20, 30] {
        assert!(opens(&rig.step(tick, &[], &far)), "try at tick {tick}");
    }
    assert!(!opens(&rig.step(40, &[], &far)));
}

// ---- policy v11, a goal whose lock is spent does not hold the bot -------

fn door_descriptor(id: EntityId, git_index: u32) -> EntityDescriptor {
    EntityDescriptor {
        id,
        kind: EntityKind::Door,
        tag: None,
        template: None,
        model: None,
        head: None,
        git_index: Some(git_index),
        sound_audio: None,
    }
}

/// Two doors out of `m_b`: door 0 leads on toward the destination `m_d` and is
/// locked; door 1 leads to `m_x`, which is no nearer. Neither is in sight.
fn two_door_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = chain_rig("m_b");
    // Door 0 of `m_b` is the chain's own; a second door leads to a module that
    // reaches nothing.
    let side_door = rig.graph.node(NodeKind::Object, "obj:m_b/door#1");
    let side_transition = rig
        .graph
        .node(NodeKind::Transition, "transition:m_b/door#1");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let m_x = rig.graph.node(NodeKind::Module, "module:m_x");
    rig.graph.edge(m_b, EdgeKind::Contains, side_door, "");
    rig.graph
        .edge(side_door, EdgeKind::Transition, side_transition, "");
    rig.graph.edge(side_transition, EdgeKind::Leads, m_x, "");
    let locked = EntityId::new(10, 0);
    let side = EntityId::new(11, 0);
    rig.module.entities.push(door_descriptor(locked, 0));
    rig.module.entities.push(door_descriptor(side, 1));
    rig.add(locked, EntityKind::Door, Some(false));
    rig.add(side, EntityKind::Door, Some(false));
    (rig, locked, side)
}

fn far_door_affordance(target: EntityId, locked: bool) -> Affordance {
    Affordance {
        target,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 60_000,
        in_range: false,
        line_of_sight: Some(false),
        hostile: None,
        open: Some(false),
        locked: Some(locked),
        unavailable: None,
        extra: Vec::new(),
    }
}

fn interacts_with(dec: &Decision, who: EntityId) -> bool {
    dec.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == who))
}

#[test]
fn a_locked_goal_with_no_way_left_gives_way_to_the_next_goal() {
    let (mut rig, locked, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
        ],
    );
    // The nearer goal is tried first: one plain interaction, as the keys and
    // the scripted hooks want.
    let first = rig.step(10, &[], &q);
    assert!(interacts_with(&first, locked), "{first:?}");
    // Nothing else opens it (no Security, no bash, no other member): the
    // bot goes for the other door instead of waiting at this one.
    let mut went_elsewhere = false;
    for tick in 11..40 {
        let dec = rig.step(tick, &[], &q);
        if interacts_with(&dec, side) {
            went_elsewhere = true;
            break;
        }
    }
    assert!(went_elsewhere, "the second door is never tried");
}

// ---- policy v12: tested items, bodies, spent doors --------------------------

fn tagged(id: u32, tag: &str, slots: &[u8]) -> ItemView {
    ItemView {
        tag: tag.to_string(),
        ..pack_item(id, slots)
    }
}

/// A graph in which the scripts of `module` read slot `slot` for `tag`.
fn worn_test_graph(module: &str, tag: &str, slot: u8) -> PlotGraph {
    let mut graph = PlotGraph::new("test");
    let item = graph.node(NodeKind::Item, &format!("item:{tag}"));
    graph.set_attr(item, "tag", tag);
    graph.set_attr(item, "slots", slot.to_string());
    graph.set_attr(item, "modules", module);
    graph
}

#[test]
fn an_item_a_script_reads_from_a_slot_is_worn_there() {
    let mut rig = Rig::new();
    rig.graph = worn_test_graph("end_m01aa", "disguise", 1);
    // The pack holds the disguise and the armour is worn.
    let q = gear_results(
        rig.player,
        vec![tagged(50, "Disguise", &[1])],
        vec![EquippedView {
            slot: 1,
            item: tagged(51, "armour", &[1]),
        }],
    );
    let first = rig.step(10, &[], &q);
    assert_eq!(equip_slot(&first), Some(1), "{first:?}");
    assert_eq!(first.reasons[0].code, "wear_tested_item");
    // Tried once per module: a refusal is not repeated.
    assert_eq!(equip_slot(&rig.step(11, &[], &q)), None);
}

#[test]
fn an_item_no_script_of_this_module_reads_is_not_worn_for_it() {
    let mut rig = Rig::new();
    rig.graph = worn_test_graph("another_module", "disguise", 1);
    let q = gear_results(
        rig.player,
        vec![tagged(50, "disguise", &[1])],
        vec![EquippedView {
            slot: 1,
            item: tagged(51, "armour", &[1]),
        }],
    );
    let dec = rig.step(10, &[], &q);
    assert_ne!(
        dec.reasons.first().map(|r| r.code.as_str()),
        Some("wear_tested_item")
    );
}

#[test]
fn the_tested_item_worn_is_not_swapped_out_for_better_armour() {
    let mut rig = Rig::new();
    rig.graph = worn_test_graph("end_m01aa", "disguise", 1);
    // The disguise is on; the armour in the pack has not been compared yet.
    let q = gear_results(
        rig.player,
        vec![tagged(51, "armour", &[1])],
        vec![EquippedView {
            slot: 1,
            item: tagged(50, "Disguise", &[1]),
        }],
    );
    let dec = rig.step(10, &[], &q);
    assert_eq!(equip_slot(&dec), None, "{dec:?}");
    assert!(
        dec.queries.is_empty(),
        "no comparison is asked for: {dec:?}"
    );
}

fn takes_all(dec: &Decision, who: EntityId) -> bool {
    dec.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::TakeAll { container, .. } if *container == who))
}

fn not_open_refusal(tick: u64) -> CoreEvent {
    CoreEvent::CommandResult {
        tick: Tick(tick),
        id: cotoroid_protocol::CommandId(9),
        outcome: cotoroid_protocol::CommandOutcome::Rejected(
            cotoroid_protocol::RejectReason::CannotTake(cotoroid_protocol::TakeRefusal::NotOpen),
        ),
    }
}

#[test]
fn a_take_refused_as_not_open_is_made_again_after_a_wait() {
    let mut rig = Rig::new();
    let body = EntityId::new(6, 0);
    rig.add(body, EntityKind::Creature, None);
    let far = results(rig.player, vec![body_affordance(body, 3_000, false)]);
    let first = rig.step(10, &[], &far);
    assert!(interacts_with(&first, body), "{first:?}");
    let near = results(rig.player, vec![body_affordance(body, 800, true)]);
    let take = rig.step(11, &[], &near);
    assert!(takes_all(&take, body), "{take:?}");
    // The order to open had not finished: the core refuses. The body is left
    // alone for a few ticks, then taken from again.
    let during = rig.step(12, &[not_open_refusal(11)], &near);
    assert!(!takes_all(&during, body), "{during:?}");
    let later = rig.step(30, &[], &near);
    assert!(takes_all(&later, body), "{later:?}");
}

#[test]
fn a_body_that_never_opens_is_given_up_after_a_few_refusals() {
    let mut rig = Rig::new();
    let body = EntityId::new(6, 0);
    rig.add(body, EntityKind::Creature, None);
    let far = results(rig.player, vec![body_affordance(body, 3_000, false)]);
    rig.step(10, &[], &far);
    let near = results(rig.player, vec![body_affordance(body, 800, true)]);
    let mut takes = 0;
    for round in 0..40_u64 {
        let tick = 11 + round * 20;
        let events = if round == 0 {
            Vec::new()
        } else {
            vec![not_open_refusal(tick - 1)]
        };
        if takes_all(&rig.step(tick, &events, &near), body) {
            takes += 1;
        }
    }
    assert!((2..=10).contains(&takes), "{takes} takes");
}

#[test]
fn the_body_of_a_creature_that_was_a_goal_alive_is_looted() {
    let mut rig = chain_rig("m_b");
    // A creature the graph names: the bot goes to it while it lives.
    let npc = EntityId::new(12, 0);
    let node = rig.graph.node(NodeKind::Object, "obj:m_b/creature#3");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    rig.graph.edge(m_b, EdgeKind::Contains, node, "");
    let mut descriptor = door_descriptor(npc, 3);
    descriptor.kind = EntityKind::Creature;
    rig.module.entities.push(descriptor);
    rig.add(npc, EntityKind::Creature, None);
    let far = results(
        rig.player,
        vec![creature_affordance(npc, 60_000, false, false)],
    );
    let first = rig.step(10, &[], &far);
    assert!(interacts_with(&first, npc), "{first:?}");
    // It dies; its body affords `OpenContainer` and is opened, not skipped
    // as already visited.
    let body = results(rig.player, vec![body_affordance(npc, 3_000, false)]);
    let dec = rig.step(20, &[died(20, npc)], &body);
    assert!(interacts_with(&dec, npc), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "open_body");
}

fn near_door_affordance(target: EntityId, distance_mm: u64) -> Affordance {
    Affordance {
        distance_mm,
        in_range: false,
        line_of_sight: Some(true),
        ..far_door_affordance(target, false)
    }
}

#[test]
fn a_door_into_a_module_whose_last_visit_changed_nothing_comes_last() {
    let (mut rig, onward, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            near_door_affordance(onward, 2_000),
            near_door_affordance(side, 4_000),
        ],
    );
    // Entered `m_c` and left it at once with nothing changed: the door back
    // into it (door 0 of `m_b`) is spent while the world stays as it is.
    rig.module.module = "m_c".to_string();
    rig.step(1, &[], &q);
    rig.module.module = "m_b".to_string();
    let dec = rig.step(2, &[], &q);
    assert!(interacts_with(&dec, side), "{dec:?}");
    assert!(!interacts_with(&dec, onward), "{dec:?}");
}

#[test]
fn a_visit_that_changed_the_world_leaves_its_door_open() {
    let (mut rig, onward, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            near_door_affordance(onward, 2_000),
            near_door_affordance(side, 4_000),
        ],
    );
    rig.module.module = "m_c".to_string();
    rig.step(1, &[], &q);
    // Something died in `m_c`: the visit was not idle.
    rig.step(2, &[died(2, EntityId::new(99, 0))], &q);
    rig.module.module = "m_b".to_string();
    // Rule 8c leaves a door back to the module just left alone (policy v20);
    // rule 9 weighs it by its distance, not as a spent door.
    let only_onward = results(rig.player, vec![near_door_affordance(onward, 2_000)]);
    let _ = side;
    let dec = rig.step(3, &[], &only_onward);
    assert!(interacts_with(&dec, onward), "{dec:?}");
    assert!(
        dec.candidates
            .iter()
            .all(|c| !c.detail.contains("attempts=1000")),
        "{dec:?}"
    );
}

// ---- policy v13: replies by what they set going, committed casts -----------

/// A graph for the conversation `test_menu`: `plain` replies run nothing, the
/// reply `attacking` runs an action script that orders an attack, the reply
/// `journal` leads to an entry that sets a journal entry.
fn menu_graph(plain: &[u32], attacking: u32, journal: Option<u32>) -> PlotGraph {
    let mut graph = PlotGraph::new("test");
    for r in plain {
        graph.node(NodeKind::DialogueNode, &format!("dlg:test_menu#r{r}"));
    }
    let reply = graph.node(
        NodeKind::DialogueNode,
        &format!("dlg:test_menu#r{attacking}"),
    );
    let script = graph.node(NodeKind::Script, "script:scr_fight");
    graph.set_attr(script, "attacks", "true");
    graph.edge(reply, EdgeKind::RunsScript, script, "action");
    if let Some(j) = journal {
        let reply = graph.node(NodeKind::DialogueNode, &format!("dlg:test_menu#r{j}"));
        let entry = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e9");
        let quest = graph.node(NodeKind::JournalEntry, "journal:q#10");
        graph.edge(reply, EdgeKind::Next, entry, "");
        graph.edge(entry, EdgeKind::SetsJournal, quest, "");
    }
    graph
}

fn chosen_offer(dec: &Decision) -> Option<u32> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::SelectReply { reply, .. } => Some(*reply),
        _ => None,
    })
}

#[test]
fn a_reply_the_graph_does_not_place_is_chosen_by_what_it_sets_going() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.graph = menu_graph(&[0, 7], 3, None);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3, 7]);
    let dec = rig.step(10, &[], &menu_identity());
    // The first reply is the old choice; the one that ends in a fight wins.
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
    assert!(
        dec.candidates
            .iter()
            .any(|c| c.target == "reply_#1" && c.detail.contains("change=2")),
        "{:?}",
        dec.candidates
    );
}

#[test]
fn a_reply_that_moves_the_plot_beats_one_that_does_nothing_and_loses_to_a_fight() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    // Replies 0 (nothing), 5 (journal), 8 (fight).
    rig.graph = menu_graph(&[0], 8, Some(5));
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 5]);
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "journal over nothing: {dec:?}");
    let mut rig = Rig::new();
    rig.graph = menu_graph(&[0], 8, Some(5));
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 5, 8]);
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(2), "fight over journal: {dec:?}");
}

#[test]
fn a_reply_picked_again_and_again_gives_way_to_the_others() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.graph = menu_graph(&[0, 7], 3, None);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3, 7]);
    for (tick, id) in [(10, 1u64), (11, 2), (12, 3)] {
        // A new conversation each time, so only the count over the run differs.
        if let Some(d) = &mut rig.snapshot.dialogue {
            d.conversation = ConversationId(id);
        }
        let identity = vec![QueryResult::DialogueIdentity(Some(DialogueIdentityView {
            resref: "test_menu".to_string(),
            entry: 0,
            conversation_id: ConversationId(id),
        }))];
        let dec = rig.step(tick, &[], &identity);
        assert_eq!(chosen_offer(&dec), Some(1), "tick {tick}: {dec:?}");
    }
    // Three picks over the run: the next reply is tried.
    if let Some(d) = &mut rig.snapshot.dialogue {
        d.conversation = ConversationId(4);
    }
    let identity = vec![QueryResult::DialogueIdentity(Some(DialogueIdentityView {
        resref: "test_menu".to_string(),
        entry: 0,
        conversation_id: ConversationId(4),
    }))];
    let dec = rig.step(13, &[], &identity);
    assert_eq!(chosen_offer(&dec), Some(0), "{dec:?}");
}

#[test]
fn a_committed_cast_is_not_replaced_by_the_next_order() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.add(npc, EntityKind::Creature, None);
    let cast = CurrentActionView {
        action_id: ActionId(5),
        kind: ActionKind::Cast,
        phase: ActionPhase::Committed,
        target: Some(ActionTargetView::Entity(rig.player)),
    };
    let busy = vec![
        status_doing(rig.player, None, Some(cast)),
        QueryResult::Affordances(vec![talk_affordance(npc)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    // The creature is in reach and wants a conversation, but the cast cannot
    // be replaced: nothing is ordered while it runs.
    let dec = rig.step(10, &[], &busy);
    assert!(dec.commands.is_empty(), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "committed_cast_runs");
    // Once it is over the conversation is started.
    let free = results(rig.player, vec![talk_affordance(npc)]);
    let dec = rig.step(11, &[], &free);
    assert_eq!(dec.reasons[0].code, "talk_npc", "{dec:?}");
}

/// The module `m_b` of the chain with a creature that carries `disguise`, an
/// item that the scripts of the next module `m_c` read from slot 1. Both the
/// creature and the door on toward the destination are far and out of sight.
fn carrier_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = chain_rig("m_b");
    let item = rig.graph.node(NodeKind::Item, "item:disguise");
    rig.graph.set_attr(item, "tag", "disguise");
    rig.graph.set_attr(item, "slots", "1");
    rig.graph.set_attr(item, "modules", "m_c");
    let carrier_node = rig.graph.node(NodeKind::Object, "obj:m_b/creature#3");
    rig.graph.set_attr(carrier_node, "kind", "creature");
    rig.graph.edge(carrier_node, EdgeKind::Holds, item, "");
    let door = EntityId::new(10, 0);
    let carrier = EntityId::new(11, 0);
    rig.module.entities.push(door_descriptor(door, 0));
    rig.module.entities.push(EntityDescriptor {
        kind: EntityKind::Creature,
        git_index: Some(3),
        ..door_descriptor(carrier, 3)
    });
    rig.add(door, EntityKind::Door, Some(false));
    rig.add(carrier, EntityKind::Creature, None);
    (rig, door, carrier)
}

fn carrier_results(
    rig: &Rig,
    door: EntityId,
    carrier: EntityId,
    worn: Vec<EquippedView>,
) -> Vec<QueryResult> {
    vec![
        status(rig.player, None),
        QueryResult::Affordances(vec![
            far_door_affordance(door, false),
            creature_affordance(carrier, 50_000, false, false),
        ]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(worn),
        QueryResult::Journal(Vec::new()),
    ]
}

#[test]
fn what_carries_an_item_the_route_tests_is_sought_before_the_way_on() {
    let (mut rig, door, carrier) = carrier_rig();
    let q = carrier_results(&rig, door, carrier, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, carrier), "{dec:?}");
    assert!(!interacts_with(&dec, door));
}

#[test]
fn an_item_already_held_sends_the_bot_on_its_way() {
    let (mut rig, door, carrier) = carrier_rig();
    let q = carrier_results(
        &rig,
        door,
        carrier,
        vec![EquippedView {
            slot: 1,
            item: tagged(50, "Disguise", &[1]),
        }],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, door), "{dec:?}");
    assert!(!interacts_with(&dec, carrier));
}

// ---- policy v14: no way back, no looting under fire ------------------------

/// The chain module `m_c`, entered from `m_b`, with a door back to `m_b`
/// (nearer) and the door on to `m_d` (farther), both closed and in reach.
fn arrival_rig(from: &str) -> (Rig, EntityId, EntityId) {
    let mut rig = chain_rig(from);
    let m_c = rig.graph.node(NodeKind::Module, "module:m_c");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let back = rig.graph.node(NodeKind::Object, "obj:m_c/door#1");
    let back_tr = rig
        .graph
        .node(NodeKind::Transition, "transition:m_c/door#1");
    rig.graph.edge(m_c, EdgeKind::Contains, back, "");
    rig.graph.edge(back, EdgeKind::Transition, back_tr, "");
    rig.graph.edge(back_tr, EdgeKind::Leads, m_b, "");
    let forward = EntityId::new(10, 0);
    let backward = EntityId::new(11, 0);
    rig.module.entities.push(door_descriptor(forward, 0));
    rig.module.entities.push(door_descriptor(backward, 1));
    rig.add(forward, EntityKind::Door, Some(false));
    rig.add(backward, EntityKind::Door, Some(false));
    // The bot is in `` first, then `m_c`.
    let _ = rig.step(1, &[], &results(rig.player, Vec::new()));
    rig.module.module = "m_c".to_string();
    (rig, forward, backward)
}

#[test]
fn the_door_back_to_the_module_just_left_is_not_taken_on_arrival() {
    let (mut rig, forward, backward) = arrival_rig("m_b");
    let q = results(
        rig.player,
        vec![
            near_door_affordance(backward, 2_000),
            near_door_affordance(forward, 8_000),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, forward), "{dec:?}");
    assert!(!interacts_with(&dec, backward));
}

#[test]
fn the_door_back_is_taken_when_the_module_left_is_nearer_the_destination() {
    // From `m_d` into `m_c`: `m_d` is the destination, so the way back is the
    // way on.
    let (mut rig, _forward, backward) = arrival_rig("m_d");
    // `m_d` is the previous module of the arrival here; point the back door
    // at it.
    let m_d = rig.graph.node(NodeKind::Module, "module:m_d");
    let tr = rig.graph.find("transition:m_c/door#1").unwrap();
    let m_b = rig.graph.find("module:m_b").unwrap();
    rig.graph.edges.retain(|e| !(e.from == tr && e.to == m_b));
    rig.graph.edge(tr, EdgeKind::Leads, m_d, "");
    let q = results(rig.player, vec![near_door_affordance(backward, 2_000)]);
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, backward), "{dec:?}");
}

#[test]
fn a_body_is_left_while_a_hostile_is_still_fighting() {
    let mut rig = Rig::new();
    let body = EntityId::new(7, 0);
    let foe = EntityId::new(8, 0);
    rig.add(body, EntityKind::Creature, None);
    rig.add(foe, EntityKind::Creature, None);
    // A foe close by, with a body beside the leader.
    for e in rig.snapshot.entities.iter_mut().filter(|e| e.id == foe) {
        e.in_combat = true;
    }
    let q = results(
        rig.player,
        vec![
            body_affordance(body, 3_000, false),
            creature_affordance(foe, 10_000, true, true),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert_ne!(dec.reasons[0].code, "open_body", "{dec:?}");
    // With no foe about the body is opened.
    let mut rig = Rig::new();
    rig.add(body, EntityKind::Creature, None);
    let q = results(rig.player, vec![body_affordance(body, 3_000, false)]);
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "open_body", "{dec:?}");
}

// ---- policy v15: stores, skipped lines ---------------------------------------

fn stock_options(item: ItemId, category: ItemUseCategory) -> QueryResult {
    QueryResult::ItemOptions(Some(ItemOptionsView {
        item,
        activation_power: Some(1),
        raw_talent_category: None,
        use_category: category,
        legal_target_kinds: LegalTargetKinds {
            self_target: true,
            creature: true,
            placeable: false,
            door: false,
            item: false,
        },
        charges: None,
        stack_size: 1,
        equipment: Vec::new(),
    }))
}

fn store_opened(store: EntityId, credits: u32, buys: bool, stock: Vec<(ItemId, u32)>) -> CoreEvent {
    CoreEvent::StoreOpened {
        tick: Tick(10),
        store,
        customer: EntityId::new(1, 0),
        credits,
        buys,
        sells: true,
        stock: stock
            .into_iter()
            .map(|(item, price)| cotoroid_protocol::StockView {
                item: ItemView {
                    usable: true,
                    ..pack_item(item.0, &[])
                },
                infinite: true,
                price,
            })
            .collect(),
    }
}

fn store_results(
    player: EntityId,
    pack: Vec<ItemView>,
    extra: Vec<QueryResult>,
) -> Vec<QueryResult> {
    let mut q = vec![
        status(player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(pack),
        QueryResult::Equipment(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    q.extend(extra);
    q
}

#[test]
fn an_open_store_sells_the_bot_the_healing_it_can_pay_for() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let medpac = ItemId(900);
    let q = store_results(
        rig.player,
        Vec::new(),
        vec![stock_options(medpac, ItemUseCategory::HealingItem)],
    );
    let ev = [store_opened(store, 200, false, vec![(medpac, 88)])];
    let dec = rig.step(10, &ev, &q);
    // 200 credits buy two units at 88.
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Buy {
            actor: rig.player,
            store,
            item: medpac,
            count: 2,
        }],
        "{dec:?}"
    );
    // The two are bought; nothing more is affordable: the window is closed.
    let bought = CoreEvent::ItemBought {
        tick: Tick(11),
        store,
        buyer: rig.player,
        item: ItemId(950),
        base_item: 7,
        units: 2,
        price: 176,
        credits: 24,
    };
    let dec = rig.step(11, &[bought], &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseStore { actor: rig.player }],
        "{dec:?}"
    );
}

#[test]
fn a_store_with_no_healing_is_closed_at_once() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let gadget = ItemId(901);
    let q = store_results(
        rig.player,
        Vec::new(),
        vec![stock_options(gadget, ItemUseCategory::Other)],
    );
    let ev = [store_opened(store, 500, false, vec![(gadget, 10)])];
    let dec = rig.step(10, &ev, &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseStore { actor: rig.player }]
    );
}

/// Options of a pack item for gear: one legal slot with the given comparison.
fn gear_comparison(item: ItemId, comparison: Option<i32>) -> QueryResult {
    let QueryResult::ItemOptions(Some(mut opts)) = stock_options(item, ItemUseCategory::Other)
    else {
        unreachable!()
    };
    opts.activation_power = None;
    opts.equipment = vec![EquipmentSlotOption {
        slot: 4,
        legal: true,
        comparison,
    }];
    QueryResult::ItemOptions(Some(opts))
}

/// Opens a store that buys, answers its offers for `pack` at 300 credits
/// each and returns the decision that follows.
fn store_visit_decision(
    rig: &mut Rig,
    store: EntityId,
    credits: u32,
    pack: Vec<ItemView>,
    extra: Vec<QueryResult>,
) -> Decision {
    let medpac = ItemId(900);
    let offers = pack
        .iter()
        .map(|it| cotoroid_protocol::PackOffer {
            item: it.item,
            price: 300,
            refusal: None,
        })
        .collect();
    let mut all = vec![stock_options(medpac, ItemUseCategory::HealingItem)];
    all.extend(extra);
    let worn = all
        .iter()
        .position(|r| matches!(r, QueryResult::Equipment(_)))
        .map(|at| all.remove(at));
    let mut q = store_results(rig.player, pack, all);
    if let Some(worn) = worn {
        q[3] = worn;
    }
    let ev = [store_opened(store, credits, true, vec![(medpac, 88)])];
    // First the store is asked what it pays for the pack.
    let dec = rig.step(10, &ev, &q);
    // (route-v45) With it, what fits the upgrade slots of the pack's gear.
    assert_eq!(
        dec.queries.first(),
        Some(&Query::Store { store }),
        "{dec:?}"
    );
    assert!(
        dec.queries[1..]
            .iter()
            .all(|q| matches!(q, Query::UpgradeItem { .. })),
        "{dec:?}"
    );
    let view = cotoroid_protocol::StoreView {
        store,
        open: true,
        buys: true,
        sells: true,
        credits,
        stock: Vec::new(),
        pack: offers,
    };
    let _ = rig.step(11, &[], &[QueryResult::Store(Some(view))]);
    rig.step(12, &[], &q)
}

fn sells(rig: &Rig, store: EntityId, item: ItemId) -> Vec<CoreCommand> {
    vec![CoreCommand::Sell {
        actor: rig.player,
        store,
        item,
        count: 1,
    }]
}

/// Options of an item a store offers: no slot is legal yet, `slot` has the
/// comparison.
fn offered_gear(item: ItemId, slot: u8, comparison: Option<i32>) -> QueryResult {
    let QueryResult::ItemOptions(Some(mut opts)) = gear_comparison(item, comparison) else {
        unreachable!()
    };
    opts.equipment = vec![EquipmentSlotOption {
        slot,
        legal: false,
        comparison,
    }];
    QueryResult::ItemOptions(Some(opts))
}

#[test]
fn a_store_sells_the_bot_the_armour_that_beats_what_is_worn() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let (dear, good, weak) = (ItemId(901), ItemId(902), ItemId(903));
    let body = 1_u8;
    let options = vec![
        offered_gear(dear, body, Some(9)),
        offered_gear(good, body, Some(5)),
        offered_gear(weak, body, Some(-1)),
    ];
    let q = store_results(rig.player, Vec::new(), options);
    let mut ev = store_opened(
        store,
        1_000,
        false,
        vec![(dear, 4_000), (good, 900), (weak, 50)],
    );
    let CoreEvent::StoreOpened { stock, .. } = &mut ev else {
        unreachable!()
    };
    for s in stock.iter_mut() {
        s.item = pack_item(s.item.item.0, &[body]);
        s.infinite = false;
    }
    // The stock is asked about for the member, what it can pay for only.
    let dec = rig.step(10, &[ev], &q);
    assert_eq!(
        dec.queries,
        [good, weak].map(|item| Query::ItemOptions {
            actor: rig.player,
            item,
        }),
        "{dec:?}"
    );
    // The armour it can pay for that beats the one worn is bought, once.
    let dec = rig.step(11, &[], &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Buy {
            actor: rig.player,
            store,
            item: good,
            count: 1,
        }],
        "{dec:?}"
    );
    let dec = rig.step(12, &[], &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseStore { actor: rig.player }],
        "{dec:?}"
    );
    // Once it is the party's, what was read of it in the store (it was not
    // legal to wear yet) is read again.
    let closed = CoreEvent::StoreClosed {
        tick: Tick(13),
        store,
    };
    let mut q = store_results(rig.player, vec![pack_item(good.0, &[body])], Vec::new());
    q[3] = QueryResult::Equipment(vec![EquippedView {
        slot: body,
        item: pack_item(40, &[body]),
    }]);
    let dec = rig.step(13, &[closed], &q);
    assert!(
        dec.queries.contains(&Query::ItemOptions {
            actor: rig.player,
            item: good,
        }),
        "{dec:?}"
    );
}

#[test]
fn a_weapon_worse_for_everyone_is_sold_even_with_credits_to_spare() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let weak = ItemId(60);
    let pack = vec![pack_item(60, &[4])];
    let dec = store_visit_decision(
        &mut rig,
        store,
        5_000,
        pack,
        vec![gear_comparison(weak, Some(-2))],
    );
    assert_eq!(dec.commands, sells(&rig, store, weak), "{dec:?}");
}

/// (route-v136) `@sell` has an item sold that the rules would keep.
#[test]
fn a_sell_word_sells_what_the_rules_would_keep() {
    for (word, sold) in [("gea*", true), ("gear", true), ("other*", false)] {
        let mut rig = goal_rig(&format!("main there journal:syn_q @sell:{word}\n"));
        let store = EntityId::new(30, 0);
        let good = ItemId(61);
        let dec = store_visit_decision(
            &mut rig,
            store,
            5_000,
            vec![pack_item(61, &[4])],
            vec![gear_comparison(good, Some(3))],
        );
        assert_eq!(
            dec.commands == sells(&rig, store, good),
            sold,
            "{word}: {dec:?}"
        );
    }
}

#[test]
fn a_weapon_better_for_someone_is_not_sold() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let good = ItemId(61);
    let pack = vec![pack_item(61, &[4])];
    let dec = store_visit_decision(
        &mut rig,
        store,
        5_000,
        pack,
        vec![gear_comparison(good, Some(3))],
    );
    assert!(
        !dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Sell { .. })),
        "{dec:?}"
    );
    // A comparison that is not known keeps the weapon too.
    let mut rig = Rig::new();
    let pack = vec![pack_item(61, &[4])];
    let dec = store_visit_decision(
        &mut rig,
        store,
        5_000,
        pack,
        vec![gear_comparison(good, None)],
    );
    assert!(
        !dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Sell { .. })),
        "{dec:?}"
    );
}

#[test]
fn an_item_the_game_lists_as_an_upgrade_fit_is_never_sold() {
    // The protocol flags no upgrade part: one the game lists as fitting an
    // upgrade slot (`UpgradeItem`) is kept.
    use cotoroid_protocol::{UpgradeCandidateView, UpgradeItemView, UpgradeSlotView};
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let part = ItemView {
        tag: "part".to_string(),
        ..pack_item(62, &[])
    };
    let fits = QueryResult::UpgradeItem(Some(UpgradeItemView {
        item: pack_item(41, &[4]),
        equipped_by: None,
        slots: vec![UpgradeSlotView {
            slot: 0,
            upgrade_type: 1,
            installed: None,
            fits: vec![UpgradeCandidateView {
                item: part.clone(),
                row: 1,
                activates: false,
            }],
            kind: Default::default(),
        }],
        gates: Vec::new(),
    }));
    let dec = store_visit_decision(&mut rig, store, 10, vec![part], vec![fits]);
    assert!(
        !dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Sell { .. })),
        "{dec:?}"
    );
}

#[test]
fn a_stores_answer_with_upgrade_facts_is_read_before_the_next_question() {
    // Three questions in one tick end a run: the answer about the offers, with
    // what fits the pack's gear, decides nothing in its own round.
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let pack = vec![pack_item(60, &[4])];
    let q = store_results(
        rig.player,
        pack,
        vec![stock_options(ItemId(900), ItemUseCategory::HealingItem)],
    );
    let ev = [store_opened(store, 10, true, vec![(ItemId(900), 88)])];
    let asked = rig.step(10, &ev, &q);
    assert_eq!(asked.queries.first(), Some(&Query::Store { store }));
    let answer = [QueryResult::Store(None), QueryResult::UpgradeItem(None)];
    let dec = rig.step(10, &[], &answer);
    assert!(dec.queries.is_empty(), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "item_options_read", "{dec:?}");
}

#[test]
fn a_visit_buys_healing_up_to_the_stock() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let medpac = ItemId(900);
    let q = store_results(
        rig.player,
        Vec::new(),
        vec![stock_options(medpac, ItemUseCategory::HealingItem)],
    );
    let ev = [store_opened(store, 100_000, false, vec![(medpac, 20)])];
    let dec = rig.step(10, &ev, &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Buy {
            actor: rig.player,
            store,
            item: medpac,
            count: 30,
        }],
        "{dec:?}"
    );
}

#[test]
fn a_reply_that_opens_a_store_is_chosen_while_healing_is_short() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    // The pack holds no healing and the party has credits.
    let q = store_results(rig.player, Vec::new(), vec![QueryResult::Credits(100)]);
    let _ = rig.step(5, &[], &q);
    rig.graph = menu_graph(&[0, 7], 3, None);
    let script = rig.graph.find("script:scr_fight").unwrap();
    rig.graph.set_attr(script, "opens_store", "true");
    rig.graph.set_attr(script, "attacks", "false");
    // A second reply attacks (score 2 otherwise); the store one is r3 here, so
    // add an attacking reply r9.
    let atk = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#r9");
    let atk_script = rig.graph.node(NodeKind::Script, "script:scr_atk");
    rig.graph.set_attr(atk_script, "attacks", "true");
    rig.graph
        .edge(atk, EdgeKind::RunsScript, atk_script, "action");
    rig.snapshot = menu_snapshot(rig.player, npc, &[9, 3, 0]);
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}

#[test]
fn a_spoken_line_is_skipped_once_after_a_moment() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0]);
    if let Some(d) = rig.snapshot.dialogue.as_mut() {
        d.phase = DialoguePhase::Speaking { ticks_left: 900 };
    }
    let first = rig.step(10, &[], &menu_identity());
    assert!(!matches!(
        first.commands.first(),
        Some(CoreCommand::SkipNode { .. })
    ));
    let skip = rig.step(80, &[], &menu_identity());
    assert_eq!(
        skip.commands,
        vec![CoreCommand::SkipNode {
            actor: rig.player,
            node: DialogueNodeId(3),
        }],
        "{skip:?}"
    );
    // Once only.
    let again = rig.step(81, &[], &menu_identity());
    assert!(!matches!(
        again.commands.first(),
        Some(CoreCommand::SkipNode { .. })
    ));
}

// ---- policy v16: the far-module hold is for the first module of the run, or a leader that came in at 1 hit point ----

/// A rig that has already been in `m_x` and now stands in `m_a` (three module
/// changes from `m_d`): `m_a` is not the first module of the run.
fn later_far_rig() -> Rig {
    let mut rig = chain_rig("m_x");
    let full = heal_results(rig.player, 18, 18, 3);
    rig.step(5, &[], &full);
    rig.module.module = "m_a".to_string();
    rig
}

#[test]
fn a_leader_that_came_in_healthy_is_healed_in_a_far_module() {
    let mut rig = later_far_rig();
    let full = heal_results(rig.player, 18, 18, 3);
    assert!(!healed(&rig.step(10, &[], &full)));
    let low = heal_results(rig.player, 3, 18, 3);
    assert!(healed(&rig.step(20, &[classic_refusal()], &low)));
}

#[test]
fn the_first_module_of_the_run_is_held_even_when_the_leader_came_in_healthy() {
    let mut rig = chain_rig("m_a");
    let full = heal_results(rig.player, 18, 18, 3);
    assert!(!healed(&rig.step(10, &[], &full)));
    let low = heal_results(rig.player, 5, 18, 3);
    assert!(!healed(&rig.step(20, &[], &low)));
}

#[test]
fn a_leader_that_came_in_at_one_hit_point_is_held_until_it_is_above_one() {
    let mut rig = later_far_rig();
    let one = heal_results(rig.player, 1, 18, 3);
    assert!(!healed(&rig.step(10, &[], &one)));
    let up = heal_results(rig.player, 18, 18, 3);
    assert!(!healed(&rig.step(20, &[], &up)));
    let low = heal_results(rig.player, 2, 18, 3);
    assert!(healed(&rig.step(30, &[], &low)));
}

#[test]
fn a_guard_with_no_prevented_hit_for_a_long_while_is_taken_as_lifted() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 1, 9, 3);
    let absorbed = [damaged(9, rig.player, 7, Some(DamagePrevented::MinOneHp))];
    assert!(!healed(&rig.step(10, &absorbed, &q)));
    assert!(!healed(&rig.step(800, &[], &q)));
    assert!(healed(&rig.step(1_200, &[], &q)));
}

// ---- policy v17: a reply that may turn creatures hostile comes last; a trip for an item ----

#[test]
fn a_reply_after_which_creatures_may_turn_hostile_gives_way_to_the_others() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    // r3 would come first (it fights); with a faction change on it instead,
    // it comes last.
    rig.graph = menu_graph(&[0, 7], 3, None);
    let script = rig.graph.find("script:scr_fight").unwrap();
    rig.graph.set_attr(script, "attacks", "false");
    rig.graph.set_attr(script, "changes_faction", "true");
    rig.snapshot = menu_snapshot(rig.player, npc, &[3, 0, 7]);
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}

/// `m_b` of the chain, entered first from nowhere, with the door on to `m_c`
/// and a door back to `m_a`, where a creature's conversation opens a store.
fn store_trip_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = chain_rig("m_b");
    let m_a = rig.graph.node(NodeKind::Module, "module:m_a");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let back = rig.graph.node(NodeKind::Object, "obj:m_b/door#1");
    let back_tr = rig
        .graph
        .node(NodeKind::Transition, "transition:m_b/door#1");
    rig.graph.edge(m_b, EdgeKind::Contains, back, "");
    rig.graph.edge(back, EdgeKind::Transition, back_tr, "");
    rig.graph.edge(back_tr, EdgeKind::Leads, m_a, "");
    let merchant = rig.graph.node(NodeKind::Object, "obj:m_a/creature#0");
    let talk = rig.graph.node(NodeKind::DialogueNode, "dlg:shop#r0");
    let script = rig.graph.node(NodeKind::Script, "script:scr_shop");
    rig.graph.set_attr(script, "opens_store", "true");
    rig.graph.edge(merchant, EdgeKind::StartsDialogue, talk, "");
    rig.graph.edge(talk, EdgeKind::RunsScript, script, "action");
    let forward = EntityId::new(10, 0);
    let backward = EntityId::new(11, 0);
    rig.module.entities.push(door_descriptor(forward, 0));
    rig.module.entities.push(door_descriptor(backward, 1));
    rig.add(forward, EntityKind::Door, Some(false));
    rig.add(backward, EntityKind::Door, Some(false));
    (rig, forward, backward)
}

#[test]
fn a_door_toward_a_module_with_a_merchant_is_taken_while_healing_is_short() {
    let (mut rig, forward, backward) = store_trip_rig();
    let mut q = results(
        rig.player,
        vec![
            near_door_affordance(forward, 2_000),
            near_door_affordance(backward, 8_000),
        ],
    );
    q.push(QueryResult::Credits(100));
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, backward), "{dec:?}");
    assert!(!interacts_with(&dec, forward));
}

#[test]
fn with_no_credits_the_way_on_is_taken() {
    let (mut rig, forward, backward) = store_trip_rig();
    let q = results(
        rig.player,
        vec![
            near_door_affordance(forward, 2_000),
            near_door_affordance(backward, 8_000),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, forward), "{dec:?}");
    assert!(!interacts_with(&dec, backward));
}

// ---- policy route-v19: query cost, save starts, the galaxy map, the build plan ----

use cotoroid_playtest::{
    BuildPlan, ScenarioConfig, StartKind, granted_force_class, module_area, planet_of_module,
    planet_to_pick, planned_level, trigger_stand_point,
};
use cotoroid_protocol::{
    FaceClass, FaceView, GalaxyMapView, LevelUpClassView, LevelUpFeatView, LevelUpOptionsView,
    PlanetView, PlayContext, RowText, WalkmeshView,
};

fn asks_affordances_of(dec: &Decision, actor: EntityId) -> bool {
    dec.queries
        .iter()
        .any(|q| matches!(q, Query::Affordances { actor: a } if *a == actor))
}

/// One whole tick as the runner plays it: the first round, then its answers.
fn tick(rig: &mut Rig, at: u64, events: &[CoreEvent], answers: &[QueryResult]) -> (bool, Decision) {
    let first = rig.step(at, events, &[]);
    let asked = asks_affordances_of(&first, rig.player);
    (asked, rig.step(at, events, answers))
}

fn two_member_rig() -> (Rig, EntityId) {
    let mut rig = Rig::new();
    let member = EntityId::new(2, 0);
    rig.add(member, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![rig.player, member];
    (rig, member)
}

#[test]
fn the_first_round_does_not_ask_for_a_companions_affordances() {
    let (mut rig, member) = two_member_rig();
    let first = rig.step(10, &[], &[]);
    assert!(asks_affordances_of(&first, rig.player));
    assert!(!asks_affordances_of(&first, member));
    assert!(
        first
            .queries
            .iter()
            .any(|q| matches!(q, Query::CharacterStatus { actor } if *actor == member)),
        "its status is still read"
    );
}

/// A locked door the leader cannot open, with a companion whose skill is
/// higher: the lock rule's question is whether the companion is trained.
fn lock_with_skilled_member() -> (Rig, EntityId, EntityId, Vec<QueryResult>) {
    let (mut rig, member) = two_member_rig();
    let door = EntityId::new(9, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let mut q = results(rig.player, vec![locked_door_affordance(door)]);
    q.push(QueryResult::CharacterStatus(Some(CharacterStatusView {
        actor: member,
        alive: true,
        current_hp: 50,
        max_hp: 50,
        pending_level: None,
        skills: BTreeMap::from([(6, 5)]),
        current_action: None,
    })));
    (rig, member, door, q)
}

#[test]
fn a_lock_asks_for_a_companions_affordances_only_when_they_decide_something() {
    let (mut rig, member, door, q) = lock_with_skilled_member();
    // The plain click first.
    let dec = rig.step(10, &[], &q);
    assert!(
        matches!(dec.commands[..], [CoreCommand::Interact { target, .. }] if target == door),
        "{dec:?}"
    );
    // Then the companion's Security option is wanted, in the same tick's
    // second round, with the whole first round asked again.
    let dec = rig.step(11, &[], &q);
    assert!(asks_affordances_of(&dec, member), "{dec:?}");
    assert!(asks_affordances_of(&dec, rig.player));
    assert!(dec.commands.is_empty());
    // With the answer the companion takes the lead.
    let mut answered = q.clone();
    answered.push(QueryResult::Affordances(vec![locked_door_affordance(door)]));
    let dec = rig.step(11, &[], &answered);
    assert!(
        matches!(dec.commands[..], [CoreCommand::SetLeader { actor }] if actor == member),
        "{dec:?}"
    );
}

#[test]
fn a_lock_with_no_abler_companion_asks_for_nothing_more() {
    let (mut rig, member, door, _) = lock_with_skilled_member();
    let q = results(rig.player, vec![locked_door_affordance(door)]);
    rig.step(10, &[], &q);
    let dec = rig.step(11, &[], &q);
    assert!(!asks_affordances_of(&dec, member), "{dec:?}");
}

#[test]
fn the_leaders_answer_is_used_again_for_a_few_ticks_when_nothing_happened() {
    let mut rig = Rig::new();
    let answers = results(rig.player, vec![]);
    let (asked, _) = tick(&mut rig, 100, &[], &answers);
    assert!(asked, "the first tick has no answer to reuse");
    for at in 101..112 {
        let no_affordances: Vec<QueryResult> = answers
            .iter()
            .filter(|r| !matches!(r, QueryResult::Affordances(_)))
            .cloned()
            .collect();
        let (asked, _) = tick(&mut rig, at, &[], &no_affordances);
        assert!(!asked, "tick {at}");
    }
    let (asked, _) = tick(&mut rig, 112, &[], &answers);
    assert!(asked, "the answer is too old now");
}

#[test]
fn a_reused_answer_still_decides() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    // Far hostile: 60 m; the fresh answer sees it, and the next tick's decision
    // comes from the kept answer.
    let fresh = results(
        rig.player,
        vec![creature_affordance(foe, 60_000, true, true)],
    );
    let (asked, dec) = tick(&mut rig, 100, &[], &fresh);
    assert!(asked);
    assert!(has_attack(&dec), "{dec:?}");
    let first = rig.step(101, &[], &[]);
    assert!(!asks_affordances_of(&first, rig.player));
    let rest = vec![status(rig.player, None), QueryResult::Inventory(Vec::new())];
    let dec = rig.step(101, &[], &rest);
    assert_eq!(dec.reasons[0].code, "combat_committed", "{dec:?}");
}

#[test]
fn an_answer_is_not_reused_after_an_event_that_may_change_it() {
    let mut rig = Rig::new();
    let answers = results(rig.player, vec![]);
    tick(&mut rig, 100, &[], &answers);
    let someone = EntityId::new(9, 0);
    let (asked, _) = tick(&mut rig, 101, &[died(101, someone)], &answers);
    assert!(asked);
}

#[test]
fn an_answer_with_a_hostile_near_stands_for_three_ticks_only() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    let answers = results(
        rig.player,
        vec![creature_affordance(foe, 20_000, true, false)],
    );
    tick(&mut rig, 100, &[], &answers);
    for at in [101, 102] {
        assert!(!asks_affordances_of(&rig.step(at, &[], &[]), rig.player));
    }
    assert!(asks_affordances_of(&rig.step(103, &[], &[]), rig.player));
}

#[test]
fn an_answer_is_not_reused_when_a_door_opens_or_the_leader_changes() {
    let mut rig = Rig::new();
    let door = EntityId::new(9, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let answers = results(rig.player, vec![]);
    tick(&mut rig, 100, &[], &answers);
    rig.snapshot
        .entities
        .iter_mut()
        .find(|e| e.id == door)
        .expect("test value")
        .open = Some(true);
    assert!(asks_affordances_of(&rig.step(101, &[], &[]), rig.player));

    let mut rig = Rig::new();
    let member = EntityId::new(2, 0);
    rig.add(member, EntityKind::Creature, None);
    let answers = results(rig.player, vec![]);
    tick(&mut rig, 100, &[], &answers);
    rig.snapshot.control.leader = Some(member);
    assert!(asks_affordances_of(&rig.step(101, &[], &[]), member));
}

fn scenario_from_save(destination: &str) -> ScenarioConfig {
    let mut s = ScenarioConfig::endar_spire("k1-patched");
    s.destination_module = destination.to_string();
    s.start_kind = StartKind::CotoroidSave;
    s
}

#[test]
fn a_run_from_a_save_does_not_hold_healing_in_its_first_module() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let low = heal_results(rig.player, 5, 18, 3);
    assert!(healed(&rig.step(10, &[classic_refusal()], &low)));
}

#[test]
fn a_save_that_stands_at_one_hit_point_is_healed() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let one = heal_results(rig.player, 1, 18, 3);
    assert!(healed(&rig.step(10, &[classic_refusal()], &one)));
}

#[test]
fn a_new_game_scenario_keeps_the_opening_hold() {
    let mut rig = chain_rig("m_a");
    let mut s = scenario_from_save("m_d");
    s.start_kind = StartKind::NewGame;
    rig.policy = RoutePolicy::for_scenario(&s);
    let low = heal_results(rig.player, 5, 18, 3);
    assert!(!healed(&rig.step(10, &[], &low)));
}

#[test]
fn a_run_from_a_save_does_not_take_a_door_backward_by_reflex() {
    // The rig stands in `m_b`: one door on, one door back to a farther module.
    let (mut rig, forward, backward) = store_trip_rig();
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    // The nearer door is the backward one here, and it is left alone.
    let q = results(
        rig.player,
        vec![
            near_door_affordance(forward, 8_000),
            near_door_affordance(backward, 2_000),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, forward), "{dec:?}");

    // In a new game the first module has no such memory: the nearest door wins.
    let (mut rig, forward, backward) = store_trip_rig();
    let q = results(
        rig.player,
        vec![
            near_door_affordance(forward, 8_000),
            near_door_affordance(backward, 2_000),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, backward), "{dec:?}");
}

#[test]
fn a_destination_the_graph_does_not_hold_is_looked_up_once_and_breaks_nothing() {
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new("not_in_the_graph");
    let q = results(rig.player, vec![]);
    for at in 1..5 {
        assert_eq!(rig.step(at, &[], &q).reasons[0].code, "idle_wait");
    }
}

#[test]
fn the_usable_pack_is_read_before_the_next_decision() {
    let mut rig = Rig::new();
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![ItemView {
            item: MEDPAC,
            base_item: 1,
            stack: 4,
            tag: "medpac".to_string(),
            equip_slots: 0,
            usable: true,
            text: cotoroid_protocol::ItemText::default(),
        }]),
        QueryResult::Journal(Vec::new()),
    ];
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "query_pack_options", "{dec:?}");
    assert!(
        matches!(dec.queries[..], [Query::ItemOptions { item, .. }] if item == MEDPAC),
        "{dec:?}"
    );
    // Asked once: a pack item with no answer does not stop the bot.
    let dec = rig.step(11, &[], &q);
    assert_ne!(dec.reasons[0].code, "query_pack_options");
}

// The galaxy map.

fn row(row: i32, label: &str) -> RowText {
    RowText {
        row,
        label: label.to_string(),
        name_ref: None,
        name: None,
    }
}

fn map(here: i32, planets: &[(i32, &str, bool)]) -> GalaxyMapView {
    GalaxyMapView {
        here,
        selected: here,
        planets: planets
            .iter()
            .map(|(r, label, open)| PlanetView {
                planet: row(*r, label),
                description_ref: None,
                description: None,
                gui_tag: String::new(),
                available: *open,
                selectable: *open,
            })
            .collect(),
    }
}

#[test]
fn a_module_area_is_the_letters_before_its_number() {
    assert_eq!(module_area("abc_m01aa"), "abc");
    assert_eq!(module_area("abcm01aa"), "abc");
    assert_eq!(module_area("ABCD_M01"), "abcd");
    assert_eq!(module_area("abc_40ac"), "abc");
    assert_eq!(module_area("plain"), "plain");
    assert_eq!(module_area("101abc"), "abc");
}

#[test]
fn a_planet_is_found_by_the_area_of_the_module() {
    let view = map(
        1,
        &[
            (0, "Other", true),
            (1, "Abc_Home", true),
            (2, "Xyzzy", true),
        ],
    );
    assert_eq!(planet_of_module(&view, "xyz_m01aa"), Some(2));
    assert_eq!(planet_of_module(&view, "abcm02"), Some(1));
    assert_eq!(planet_of_module(&view, "none_m02"), None);
}

/// The destination's own planet is shut or goes by another name: with one
/// planet open the party flies there, with two the bot does not guess, and a
/// party that is there already stays.
#[test]
fn the_only_open_planet_is_picked_when_the_destinations_is_not_open() {
    let shut = |two: bool| {
        map(
            2,
            &[
                (2, "Ship", true),
                (9, "Xyzzy", false),
                (10, "Station", true),
                (11, "Elsewhere", two),
            ],
        )
    };
    assert_eq!(planet_to_pick(&shut(false), "201xyz", None), Some(10));
    assert_eq!(planet_to_pick(&shut(false), "201none", None), Some(10));
    assert_eq!(planet_to_pick(&shut(true), "201xyz", None), None);
    // (route-v99) The plan may name the row; one that is shut is no help.
    assert_eq!(
        planet_to_pick(&shut(true), "201xyz", Some("station")),
        Some(10)
    );
    assert_eq!(planet_to_pick(&shut(true), "201xyz", Some("xyzzy")), None);
    let there = map(9, &[(9, "Xyzzy", true), (10, "Station", true)]);
    assert_eq!(planet_to_pick(&there, "201xyz", None), None);
}

fn map_rig(destination: &str) -> Rig {
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new(destination);
    rig.snapshot.control.context = PlayContext::GalaxyMap;
    rig
}

#[test]
fn an_open_map_is_answered_with_the_destinations_planet() {
    let mut rig = map_rig("xyz_m01aa");
    let dec = rig.step(10, &[], &[]);
    assert!(matches!(dec.queries[..], [Query::GalaxyMap]), "{dec:?}");
    let answer = [QueryResult::GalaxyMap(Some(map(
        1,
        &[(1, "Home", true), (2, "Xyzzy", true)],
    )))];
    let dec = rig.step(10, &[], &answer);
    assert!(
        matches!(dec.commands[..], [CoreCommand::ChoosePlanet { planet: 2 }]),
        "{dec:?}"
    );
}

#[test]
fn an_open_map_with_nothing_to_pick_is_closed_never_waited_on() {
    for planets in [
        // The party is already there.
        vec![(1, "Xyzzy", true)],
        // It is not open to the party.
        vec![(1, "Home", true), (2, "Xyzzy", false)],
        // It is not on the map.
        vec![(1, "Home", true)],
    ] {
        let mut rig = map_rig("xyz_m01aa");
        let answer = [QueryResult::GalaxyMap(Some(map(1, &planets)))];
        let dec = rig.step(10, &[], &answer);
        assert!(
            matches!(dec.commands[..], [CoreCommand::CancelGalaxyMap]),
            "{planets:?}: {dec:?}"
        );
    }
    let mut rig = map_rig("xyz_m01aa");
    let dec = rig.step(10, &[], &[QueryResult::GalaxyMap(None)]);
    assert!(matches!(dec.commands[..], [CoreCommand::CancelGalaxyMap]));
}

/// A ship: a console whose script opens the map, an exit trigger whose script
/// starts the destination, on a mesh that holds the polygon's middle.
fn ship_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new("xyz_m01aa");
    rig.module.module = "ship".to_string();
    let g = &mut rig.graph;
    let dest = g.node(NodeKind::Module, "module:xyz_m01aa");
    let ship = g.node(NodeKind::Module, "module:ship");
    let console = g.node(NodeKind::Object, "obj:ship/placeable#0");
    let trigger = g.node(NodeKind::Object, "obj:ship/trigger#0");
    let open_map = g.node(NodeKind::Script, "script:open_map");
    let leave = g.node(NodeKind::Script, "script:leave");
    g.set_attr(open_map, "opens_galaxy_map", "true");
    g.edge(ship, EdgeKind::Contains, console, "");
    g.edge(ship, EdgeKind::Contains, trigger, "");
    g.edge(console, EdgeKind::RunsScript, open_map, "OnUsed");
    g.edge(trigger, EdgeKind::RunsScript, leave, "ScriptOnEnter");
    g.edge(leave, EdgeKind::StartsModule, dest, "");
    let console_ent = EntityId::new(10, 0);
    let trigger_ent = EntityId::new(11, 0);
    rig.module.entities.push(EntityDescriptor {
        id: console_ent,
        kind: EntityKind::Placeable,
        tag: Some("console".to_string()),
        template: Some("console".to_string()),
        model: None,
        head: None,
        git_index: Some(0),
        sound_audio: None,
    });
    rig.module.entities.push(EntityDescriptor {
        id: trigger_ent,
        kind: EntityKind::Trigger,
        tag: Some("exit".to_string()),
        template: Some("exit".to_string()),
        model: None,
        head: None,
        git_index: Some(0),
        sound_audio: None,
    });
    rig.add(console_ent, EntityKind::Placeable, Some(false));
    rig.add(trigger_ent, EntityKind::Trigger, None);
    rig.module.polygons.push(PolygonView {
        entity: trigger_ent,
        points: vec![
            Position::new(0, 0, 0),
            Position::new(1_000, 0, 0),
            Position::new(1_000, 1_000, 0),
            Position::new(0, 1_000, 0),
        ],
    });
    (rig, console_ent, trigger_ent)
}

#[test]
fn a_ship_console_is_used_first_and_the_exit_is_walked_onto_after_the_answer() {
    let (mut rig, console, _) = ship_rig();
    let q = results(rig.player, vec![]);
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, console), "{dec:?}");

    // The map opens and is answered.
    rig.snapshot.control.context = PlayContext::GalaxyMap;
    let answer = [QueryResult::GalaxyMap(Some(map(
        1,
        &[(1, "Home", true), (2, "Xyzzy", true)],
    )))];
    let dec = rig.step(20, &[], &answer);
    assert!(matches!(
        dec.commands[..],
        [CoreCommand::ChoosePlanet { .. }]
    ));
    rig.snapshot.control.context = PlayContext::World;

    // The console is no goal any more; the exit is walked onto, its order
    // standing for a while.
    let dec = rig.step(30, &[], &q);
    assert!(
        matches!(
            dec.commands[..],
            [CoreCommand::MoveIntent { target, .. }] if target == Position::new(500, 500, 0)
        ),
        "{dec:?}"
    );
    let dec = rig.step(31, &[], &q);
    assert!(dec.commands.is_empty(), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "leave_ship_committed");
    let dec = rig.step(330, &[], &q);
    assert!(matches!(dec.commands[..], [CoreCommand::MoveIntent { .. }]));
}

/// (route-v152) A step aboard the ship closes the map with nothing to pick; the
/// next step, on a planet, opens it again.
#[test]
fn the_map_is_opened_again_for_a_new_destination() {
    let (mut rig, console, _) = ship_rig();
    let plan = cotoroid_playtest::goals::GoalPlan::parse(
        "planet one\nmain talk journal:aboard>=10 @direct:ship\nmain land module:xyz_m01aa\n",
    )
    .expect("test value");
    rig.policy = RoutePolicy::new("xyz_m01aa").with_goals(plan);
    let q = results(rig.player, vec![]);
    rig.step(10, &[], &q);
    rig.snapshot.control.context = PlayContext::GalaxyMap;
    let answer = [QueryResult::GalaxyMap(Some(map(1, &[(1, "Home", true)])))];
    let dec = rig.step(20, &[], &answer);
    assert!(
        matches!(dec.commands[..], [CoreCommand::CancelGalaxyMap]),
        "{dec:?}"
    );
    rig.snapshot.control.context = PlayContext::World;
    let dec = rig.step(30, &[], &q);
    assert!(!interacts_with(&dec, console), "{dec:?}");

    let told = [CoreEvent::JournalUpdated {
        tick: Tick(40),
        quest: "aboard".to_string(),
        state: 10,
        previous: None,
        source: cotoroid_protocol::JournalSource::Dialogue,
    }];
    let dec = rig.step(40, &told, &q);
    assert!(interacts_with(&dec, console), "{dec:?}");
}

fn square_mesh(x0: i64, y0: i64, x1: i64, y1: i64) -> WalkmeshView {
    let face = |a, b, c| FaceView {
        vertices: [a, b, c],
        class: FaceClass::Walkable,
        material: 0,
        room: 0,
    };
    WalkmeshView {
        vertices: vec![
            Position::new(x0, y0, 70),
            Position::new(x1, y0, 70),
            Position::new(x1, y1, 70),
            Position::new(x0, y1, 70),
        ],
        faces: vec![face(0, 1, 2), face(0, 2, 3)],
    }
}

#[test]
fn a_trigger_whose_middle_is_off_the_mesh_is_stood_in_where_the_mesh_covers_it() {
    let poly = [
        Position::new(0, 0, 0),
        Position::new(2_000, 0, 0),
        Position::new(2_000, 2_000, 0),
        Position::new(0, 2_000, 0),
    ];
    // The middle is walkable: it is the answer, at the mesh's height.
    let whole = square_mesh(-500, -500, 2_500, 2_500);
    assert_eq!(
        trigger_stand_point(&poly, &whole),
        Some(Position::new(1_000, 1_000, 70))
    );
    // Only the polygon's left strip is walkable: the point is on the strip,
    // inside the polygon.
    let strip = square_mesh(-500, -500, 400, 2_500);
    let at = trigger_stand_point(&poly, &strip).expect("test value");
    assert!((0..=400).contains(&at.x_mm), "{at:?}");
    assert_eq!(at.y_mm, 1_000, "as near the middle as the mesh lets it");
    assert_eq!(at.z_mm, 70);
    // None of it is walkable.
    let far = square_mesh(5_000, 5_000, 6_000, 6_000);
    assert_eq!(trigger_stand_point(&poly, &far), None);
    // A world with no mesh keeps the middle.
    assert_eq!(
        trigger_stand_point(&poly, &WalkmeshView::default()),
        Some(Position::new(1_000, 1_000, 0))
    );
}

// The build plan.

fn class_view(row_no: i32, held: u32, force: i32, feats: &[&str]) -> LevelUpClassView {
    LevelUpClassView {
        class: row(row_no, "class"),
        held_levels: held,
        class_level: held + 1,
        hit_points: 6,
        force_points: force,
        attack_bonus: 1,
        saves: [0; 3],
        skill_points: 2,
        skills: Vec::new(),
        granted_feats: Vec::new(),
        feat_picks: [1, 0],
        feats: feats
            .iter()
            .enumerate()
            .map(|(i, label)| LevelUpFeatView {
                feat: row(100 + i32::try_from(i).expect("test value"), label),
                regular: true,
                bonus: false,
                needs: None,
            })
            .collect(),
        power_picks: 0,
        powers: Vec::new(),
    }
}

fn level_view(new_level: u32, classes: Vec<LevelUpClassView>) -> LevelUpOptionsView {
    LevelUpOptionsView {
        actor: EntityId::new(1, 0),
        level: new_level - 1,
        new_level,
        ability_points: 0,
        abilities: [10; 6],
        classes,
    }
}

/// The options before the content's class step: the base class, then the
/// classes a character could add, a Force class among them.
fn before_the_step(new_level: u32) -> LevelUpOptionsView {
    level_view(
        new_level,
        vec![
            class_view(1, new_level - 1, 0, &["A"]),
            class_view(3, 0, 8, &["B"]),
        ],
    )
}

/// The options after it: the Force class alone (ADR-0052: levels go in the last
/// class, and `AddMultiClass` leaves a level pending).
fn after_the_step(new_level: u32, held: u32) -> LevelUpOptionsView {
    level_view(new_level, vec![class_view(3, held, 8, &["B"])])
}

#[test]
fn a_build_word_reads_as_its_parts() {
    assert_eq!(
        BuildPlan::parse("auto").expect("test value"),
        BuildPlan::default()
    );
    assert!(BuildPlan::parse("auto").expect("test value").is_auto());
    assert_eq!(
        BuildPlan::parse("hold-jedi")
            .expect("test value")
            .hold_jedi_from,
        Some(6)
    );
    assert_eq!(
        BuildPlan::parse("hold-jedi:4")
            .expect("test value")
            .hold_jedi_from,
        Some(4)
    );
    let both = BuildPlan::parse("hold-jedi:5+picks:a,b").expect("test value");
    assert_eq!(both.hold_jedi_from, Some(5));
    assert_eq!(both.picks, ["A", "B"]);
    assert_eq!(
        BuildPlan::parse("picks").expect("test value").picks.len(),
        5
    );
    assert!(BuildPlan::parse("hold-jedi:x").is_err());
    assert!(BuildPlan::parse("nonsense").is_err());
}

#[test]
fn a_force_class_a_character_could_add_is_not_the_contents_step() {
    assert_eq!(granted_force_class(&before_the_step(5)), None);
    assert_eq!(granted_force_class(&after_the_step(6, 0)), Some(3));
    let mut held_both = before_the_step(7);
    held_both.classes[1].held_levels = 1;
    assert_eq!(granted_force_class(&held_both), Some(3));
}

#[test]
fn hold_jedi_takes_levels_below_its_mark_in_the_base_class_and_holds_the_rest() {
    let plan = BuildPlan::parse("hold-jedi").expect("test value");
    let low = planned_level(&plan, &before_the_step(5)).expect("test value");
    assert_eq!(low.class, Some(1));
    assert!(low.fill_automatic);
    assert_eq!(planned_level(&plan, &before_the_step(6)), None);
    assert_eq!(planned_level(&plan, &before_the_step(7)), None);
}

#[test]
fn hold_jedi_spends_held_levels_in_the_force_class_after_the_step() {
    let plan = BuildPlan::parse("hold-jedi").expect("test value");
    for (new_level, held) in [(6, 0), (7, 1), (8, 2)] {
        let c = planned_level(&plan, &after_the_step(new_level, held)).expect("test value");
        assert_eq!(c.class, Some(3), "level {new_level}");
        assert!(c.fill_automatic);
    }
}

#[test]
fn picks_take_the_first_listed_feat_the_level_offers_as_many_as_it_has_picks() {
    let plan = BuildPlan::parse("picks:C,B,A").expect("test value");
    let mut view = level_view(3, vec![class_view(1, 2, 0, &["A", "B"])]);
    let c = planned_level(&plan, &view).expect("test value");
    assert_eq!(c.feats, [101], "B is listed before A; C is not offered");
    view.classes[0].feat_picks = [1, 1];
    assert_eq!(
        planned_level(&plan, &view).expect("test value").feats,
        [101, 100]
    );
    view.classes[0].feat_picks = [0, 0];
    assert!(
        planned_level(&plan, &view)
            .expect("test value")
            .feats
            .is_empty()
    );
}

/// The player has a level pending, and a follower too.
fn pending_rig(build: &str) -> (Rig, EntityId, Vec<QueryResult>) {
    let (mut rig, member) = two_member_rig();
    let mut s = ScenarioConfig::endar_spire("k1-patched");
    s.destination_module = "end_m01ab".to_string();
    s.build = BuildPlan::parse(build).expect("test value");
    rig.policy = RoutePolicy::for_scenario(&s);
    let q = vec![
        status(rig.player, Some(6)),
        status(member, Some(4)),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    (rig, member, q)
}

#[test]
fn the_auto_plan_asks_for_the_default_choices() {
    let (mut rig, _, q) = pending_rig("auto");
    let dec = rig.step(10, &[], &q);
    assert!(
        matches!(dec.queries[..], [Query::DefaultLevelUpChoices { actor }] if actor == rig.player),
        "{dec:?}"
    );
}

#[test]
fn a_held_level_lets_the_run_go_on_and_is_looked_at_again_later() {
    let (mut rig, member, q) = pending_rig("hold-jedi");
    let dec = rig.step(10, &[], &q);
    assert!(
        matches!(dec.queries[..], [Query::LevelUpOptions { actor }] if actor == rig.player),
        "{dec:?}"
    );
    let answer = [QueryResult::LevelUpOptions(Ok(before_the_step(6)))];
    let dec = rig.step(10, &[], &answer);
    assert_eq!(dec.reasons[0].code, "hold_level");
    assert!(dec.commands.is_empty());

    // The next tick the follower's level goes the automatic way.
    let dec = rig.step(11, &[], &q);
    assert!(
        matches!(dec.queries[..], [Query::DefaultLevelUpChoices { actor }] if actor == member),
        "{dec:?}"
    );

    // Later the options are read again, and the step has come.
    let dec = rig.step(400, &[], &q);
    assert!(
        matches!(dec.queries[..], [Query::LevelUpOptions { .. }]),
        "{dec:?}"
    );
    let answer = [QueryResult::LevelUpOptions(Ok(after_the_step(6, 0)))];
    let dec = rig.step(400, &[], &answer);
    assert!(
        matches!(
            &dec.commands[..],
            [CoreCommand::LevelUp { actor, choices }]
                if *actor == rig.player && choices.class == Some(3)
        ),
        "{dec:?}"
    );
}

#[test]
fn an_auto_build_leaves_the_header_as_it_was_and_a_plan_survives_a_round_trip() {
    let value =
        serde_json::to_value(ScenarioConfig::endar_spire("k1-patched")).expect("test value");
    assert!(!value.as_object().expect("test value").contains_key("build"));
    let back: ScenarioConfig = serde_json::from_value(value).expect("test value");
    assert!(back.build.is_auto());
    let mut s = ScenarioConfig::endar_spire("k1-patched");
    s.build = BuildPlan::parse("hold-jedi:7+picks:A").expect("test value");
    let text = serde_json::to_string(&s).expect("test value");
    assert_eq!(
        serde_json::from_str::<ScenarioConfig>(&text).expect("test value"),
        s
    );
}

// The gates: an item the route needs, held in a module off the way.

/// `m_b` of the chain with a side module `m_s` (door #1 there, a door back), in
/// which a creature carries `disguise`, read from a slot by the scripts of the
/// next module on the way.
fn item_trip_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = chain_rig("m_b");
    let g = &mut rig.graph;
    let m_b = g.find("module:m_b").expect("test value");
    let m_s = g.node(NodeKind::Module, "module:m_s");
    let side = g.node(NodeKind::Object, "obj:m_b/door#1");
    let side_tr = g.node(NodeKind::Transition, "transition:m_b/door#1");
    g.edge(m_b, EdgeKind::Contains, side, "");
    g.edge(side, EdgeKind::Transition, side_tr, "");
    g.edge(side_tr, EdgeKind::Leads, m_s, "");
    let back = g.node(NodeKind::Object, "obj:m_s/door#0");
    let back_tr = g.node(NodeKind::Transition, "transition:m_s/door#0");
    g.edge(m_s, EdgeKind::Contains, back, "");
    g.edge(back, EdgeKind::Transition, back_tr, "");
    g.edge(back_tr, EdgeKind::Leads, m_b, "");
    let item = g.node(NodeKind::Item, "item:disguise");
    g.set_attr(item, "tag", "disguise");
    g.set_attr(item, "slots", "1");
    g.set_attr(item, "modules", "m_c");
    let carrier = g.node(NodeKind::Object, "obj:m_s/creature#3");
    g.set_attr(carrier, "kind", "creature");
    g.edge(carrier, EdgeKind::Holds, item, "");
    let forward = EntityId::new(10, 0);
    let side_door = EntityId::new(11, 0);
    rig.module.entities.push(door_descriptor(forward, 0));
    rig.module.entities.push(door_descriptor(side_door, 1));
    rig.add(forward, EntityKind::Door, Some(false));
    rig.add(side_door, EntityKind::Door, Some(false));
    (rig, forward, side_door)
}

#[test]
fn a_door_toward_the_module_that_holds_a_needed_item_is_taken_before_the_way_on() {
    let (mut rig, forward, side) = item_trip_rig();
    let q = results(
        rig.player,
        vec![
            far_door_affordance(forward, false),
            far_door_affordance(side, false),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, side), "{dec:?}");
}

#[test]
fn an_item_once_held_is_not_gone_back_for_even_after_it_was_taken_away() {
    let (mut rig, forward, side) = item_trip_rig();
    let affs = vec![
        far_door_affordance(forward, false),
        far_door_affordance(side, false),
    ];
    let mut holding = results(rig.player, affs.clone());
    holding.push(QueryResult::Equipment(vec![EquippedView {
        slot: 1,
        item: tagged(50, "Disguise", &[1]),
    }]));
    let dec = rig.step(10, &[], &holding);
    assert!(interacts_with(&dec, forward), "{dec:?}");
    // A script took it: the bot does not walk back for it.
    let dec = rig.step(4_000, &[], &results(rig.player, affs));
    assert!(!interacts_with(&dec, side), "{dec:?}");
}

#[test]
fn a_module_visited_twice_without_the_item_is_no_goal_any_more() {
    let (mut rig, forward, side) = item_trip_rig();
    let q = results(
        rig.player,
        vec![
            far_door_affordance(forward, false),
            far_door_affordance(side, false),
        ],
    );
    rig.step(10, &[], &q);
    for at in [20, 40] {
        rig.module.module = "m_s".to_string();
        rig.step(at, &[], &results(rig.player, Vec::new()));
        rig.module.module = "m_b".to_string();
        // A death: the visit is not called idle, only the count stops it.
        let step = died(at + 5, EntityId::new(30, 0));
        rig.step(
            at + 5,
            std::slice::from_ref(&step),
            &results(rig.player, Vec::new()),
        );
    }
    let dec = rig.step(60, &[], &q);
    assert!(interacts_with(&dec, forward), "{dec:?}");
}

#[test]
fn a_door_found_shut_is_not_planned_through_until_the_world_changes() {
    let (mut rig, forward, side) = item_trip_rig();
    let mut shut = far_door_affordance(side, false);
    shut.locked = Some(true);
    let q = results(rig.player, vec![far_door_affordance(forward, false), shut]);
    // The plain click on the shut door first.
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, side), "{dec:?}");
    // Nothing else opens it: the way on, at once.
    let dec = rig.step(11, &[], &q);
    assert!(interacts_with(&dec, forward), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "interact_candidate");
}

#[test]
fn a_committed_round_spends_no_try_of_a_body() {
    let mut rig = Rig::new();
    let body = EntityId::new(9, 0);
    rig.add(body, EntityKind::Creature, None);
    rig.snapshot
        .entities
        .iter_mut()
        .find(|e| e.id == body)
        .expect("test value")
        .dead = true;
    let round = CurrentActionView {
        action_id: ActionId(1),
        kind: ActionKind::Attack,
        target: Some(ActionTargetView::Entity(EntityId::new(8, 0))),
        phase: ActionPhase::Committed,
    };
    let busy = vec![
        status_doing(rig.player, None, Some(round)),
        QueryResult::Affordances(vec![body_affordance(body, 2_000, false)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    // More ticks than a body has tries.
    for at in 10..20 {
        let dec = rig.step(at, &[], &busy);
        assert!(dec.commands.is_empty(), "{dec:?}");
        assert_eq!(dec.reasons[0].code, "round_runs_out");
    }
    let free = results(rig.player, vec![body_affordance(body, 2_000, false)]);
    let dec = rig.step(30, &[], &free);
    assert!(interacts_with(&dec, body), "{dec:?}");
}

// ---- policy route-v20: free items, Force powers, rest, conversations that go
// round, screens, the walk to a trigger ------------------------------------------

fn rejected(tick: u64, reason: cotoroid_protocol::RejectReason) -> CoreEvent {
    CoreEvent::CommandResult {
        tick: Tick(tick),
        id: cotoroid_protocol::CommandId(1),
        outcome: cotoroid_protocol::CommandOutcome::Rejected(reason),
    }
}

/// Classic's answer to `Rest`, once: a test of a later rule starts from it.
fn classic_refusal() -> CoreEvent {
    rejected(
        0,
        cotoroid_protocol::RejectReason::CannotRest(cotoroid_protocol::RestRefusal::NotInGame),
    )
}

fn heal_queue(dec: &Decision) -> Option<QueueMode> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::UseItem { queue, .. } => Some(*queue),
        _ => None,
    })
}

fn power(spell: i32, cost: i32, hostile: bool) -> cotoroid_protocol::PowerView {
    cotoroid_protocol::PowerView {
        spell,
        label: String::new(),
        cost,
        vitality: 0,
        range_mm: None,
        hostile,
        affordable: true,
        line: spell,
        tier: 0,
        blocked: None,
        conversation: false,
    }
}

fn effect_of(spell: i32, kind: cotoroid_protocol::EffectKind, target: EntityId) -> CoreEvent {
    CoreEvent::EffectApplied {
        tick: Tick(1),
        target,
        effect: 1,
        kind,
        values: Vec::new(),
        creator: None,
        spell,
        duration: cotoroid_protocol::EffectDuration::Instant,
        expires: None,
    }
}

fn cast_of(dec: &Decision) -> Option<(EntityId, i32, EntityId, QueueMode)> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::CastPower {
            actor,
            power,
            target,
            queue,
        } => Some((*actor, *power, *target, *queue)),
        _ => None,
    })
}

fn force_sheet(actor: EntityId, points: i32, max: i32) -> cotoroid_protocol::CharacterSheetView {
    let a = serde_json::json!({"base": 10, "effective": 10, "modifier": 0});
    let json = serde_json::json!({
        "actor": actor,
        "name_refs": [null, null],
        "name": null,
        "classes": [],
        "level": 1,
        "experience": 0,
        "next_level_experience": null,
        "pending_level": null,
        "abilities": [a, a, a, a, a, a],
        "hit_points": 1,
        "max_hit_points": 1,
        "force_points": points,
        "max_force_points": max,
        "defence": 10,
        "base_attack_bonus": 0,
        "melee_attack_bonus": 0,
        "ranged_attack_bonus": 0,
        "saves": [0, 0, 0],
        "skills": [],
        "feats": [],
        "powers": [],
        "alignment": 50,
        "mastery": null,
    });
    serde_json::from_value(json).expect("a sheet")
}

/// Two ticks as the runner plays them: the first reads the lists, the next the
/// sheets, which give every caster `points` Force points. The second decides.
fn powered_step_with(
    rig: &mut Rig,
    tick: u64,
    events: &[CoreEvent],
    answers: &[QueryResult],
    lists: &[Vec<cotoroid_protocol::PowerView>],
    points: i32,
) -> Decision {
    let mut last = Decision::default();
    for at in [tick - 1, tick] {
        let first = rig.step(at, events, &[]);
        let mut full = answers.to_vec();
        let asked = first
            .queries
            .iter()
            .any(|q| matches!(q, Query::Powers { .. }));
        if asked {
            full.extend(lists.iter().cloned().map(QueryResult::Powers));
        }
        for q in &first.queries {
            if let Query::CharacterSheet { actor } = q {
                full.push(QueryResult::CharacterSheet(Some(force_sheet(
                    *actor, points, points,
                ))));
            }
        }
        last = rig.step(at, events, &full);
    }
    last
}

fn powered_step(
    rig: &mut Rig,
    tick: u64,
    events: &[CoreEvent],
    answers: Vec<QueryResult>,
    lists: &[Vec<cotoroid_protocol::PowerView>],
) -> Decision {
    powered_step_with(rig, tick, events, &answers, lists, 100)
}

fn hurt_status(actor: EntityId, hp: i32, max_hp: i32) -> QueryResult {
    QueryResult::CharacterStatus(Some(CharacterStatusView {
        actor,
        alive: true,
        current_hp: hp,
        max_hp,
        pending_level: None,
        skills: BTreeMap::new(),
        current_action: None,
    }))
}

fn fight_answers(player: EntityId, hp: i32, foe: EntityId) -> Vec<QueryResult> {
    vec![
        hurt_status(player, hp, 100),
        QueryResult::Affordances(vec![creature_affordance(foe, 3_000, true, true)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ]
}

#[test]
fn a_low_leader_uses_a_free_item_so_its_attack_goes_on() {
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let q = heal_results(rig.player, 10, 100, 3);
    assert_eq!(
        heal_queue(&rig.step(10, &[], &q)),
        Some(QueueMode::Free),
        "ADR-0047: a free item takes effect at once"
    );
}

#[test]
fn the_next_free_item_waits_for_the_next_round_and_the_fight_goes_on_meanwhile() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    rig.snapshot.entities[0].in_combat = true;
    let mut q = heal_results(rig.player, 10, 100, 3);
    assert!(healed(&rig.step(10, &[], &q)));
    q[1] = QueryResult::Affordances(vec![creature_affordance(foe, 3_000, true, true)]);
    let used = [CoreEvent::ItemUsed {
        tick: Tick(11),
        action: ActId(1),
        actor: rig.player,
        item: MEDPAC,
        base_item: 55,
        spell: 1,
        target: Some(rig.player),
        charges_left: 0,
        stack_left: 2,
        consumed: false,
    }];
    let next = rig.step(11, &used, &q);
    assert!(!healed(&next), "one a round: {next:?}");
    assert!(has_attack(&next), "the leader fights on: {next:?}");
    assert!(!healed(&rig.step(100, &[], &q)));
    assert!(healed(&rig.step(11 + 180, &[], &q)));
}

#[test]
fn a_refused_free_item_is_asked_again_soon_and_does_not_lose_the_target() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    rig.snapshot.entities[0].in_combat = true;
    let fight = fight_answers(rig.player, 90, foe);
    assert!(has_attack(&rig.step(5, &[], &fight)));
    let mut q = heal_results(rig.player, 10, 100, 3);
    q[1] = QueryResult::Affordances(vec![creature_affordance(foe, 3_000, true, true)]);
    assert!(healed(&rig.step(10, &[], &q)));
    let refused = [rejected(
        10,
        cotoroid_protocol::RejectReason::CannotUse(cotoroid_protocol::UseRefusal::ItemThisRound),
    )];
    let after = rig.step(11, &refused, &q);
    assert!(!healed(&after), "{after:?}");
    assert!(
        after
            .reasons
            .iter()
            .all(|r| r.code != "attack_nearest_hostile"),
        "the standing attack order is kept, not given again: {after:?}"
    );
    assert!(healed(&rig.step(50, &[], &q)));
}

#[test]
fn a_followers_pack_is_read_when_someone_is_hurt_and_heals_the_leader() {
    let mut rig = Rig::new();
    let follower = EntityId::new(2, 0);
    rig.add(follower, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![rig.player, follower];
    rig.snapshot.entities[0].in_combat = true;
    // The leader's pack is empty; the follower holds the unit.
    let mut q = heal_results(rig.player, 10, 100, 3);
    let held = q[2].clone();
    q[2] = QueryResult::Inventory(Vec::new());
    assert!(!healed(&rig.step(10, &[], &q)));
    let asked = rig.step(11, &[], &[]);
    assert!(
        asked
            .queries
            .iter()
            .any(|x| matches!(x, Query::Inventory { owner } if *owner == follower)),
        "{:?}",
        asked.queries
    );
    q.insert(3, held);
    assert!(healed(&rig.step(11, &[], &q)));
}

#[test]
fn a_hostile_power_is_cast_at_a_tough_target_as_an_order() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    let lists = [vec![power(20, 10, true)]];
    let answers = fight_answers(rig.player, 90, foe);
    let dec = powered_step(&mut rig, 10, &[], answers, &lists);
    assert_eq!(
        cast_of(&dec),
        Some((rig.player, 20, foe, QueueMode::Order)),
        "{dec:?}"
    );
}

/// (route-v129) A cast does not wait behind a walk to some container that
/// began before the foes came; behind an attack it does.
#[test]
fn a_cast_takes_the_place_of_a_walk_but_waits_for_an_attack() {
    let foe = EntityId::new(9, 0);
    for (kind, target, queue) in [
        (
            ActionKind::Interact,
            EntityId::new(17, 0),
            QueueMode::Replace,
        ),
        (ActionKind::Attack, foe, QueueMode::Order),
    ] {
        let mut rig = Rig::new();
        rig.add(foe, EntityKind::Creature, None);
        let mut answers = fight_answers(rig.player, 90, foe);
        for a in &mut answers {
            if let QueryResult::CharacterStatus(Some(s)) = a
                && s.actor == rig.player
            {
                s.current_action = Some(CurrentActionView {
                    action_id: ActionId(5),
                    kind,
                    phase: ActionPhase::Approaching,
                    target: Some(ActionTargetView::Entity(target)),
                });
            }
        }
        let lists = [vec![power(20, 10, true)]];
        let dec = powered_step(&mut rig, 10, &[], answers, &lists);
        assert_eq!(
            cast_of(&dec),
            Some((rig.player, 20, foe, queue)),
            "{kind:?}: {dec:?}"
        );
    }
}

/// (route-v137) A heal that covers little of what a round takes is not cast: the
/// leader strikes instead.
#[test]
fn a_heal_that_the_losses_outpace_is_not_cast() {
    let lists = [vec![power(5, 10, false)]];
    let foe = EntityId::new(9, 0);
    for (lost, cast) in [(30, true), (90, false)] {
        let mut rig = Rig::new();
        rig.add(foe, EntityKind::Creature, None);
        let mut healing = effect_of(5, cotoroid_protocol::EffectKind::Heal, rig.player);
        if let CoreEvent::EffectApplied { values, .. } = &mut healing {
            *values = vec![20];
        }
        let mut hit = effect_damage(9, lost, foe);
        if let CoreEvent::Damaged { target, .. } = &mut hit {
            *target = rig.player;
        }
        let answers = fight_answers(rig.player, 20, foe);
        let dec = powered_step(&mut rig, 10, &[healing, hit], answers, &lists);
        assert_eq!(cast_of(&dec).is_some(), cast, "lost {lost}: {dec:?}");
        assert_eq!(has_attack(&dec) || !cast, !cast, "lost {lost}: {dec:?}");
    }
}

/// (route-v146) Under blows the leader casts two protective powers, the
/// dearest first, and then fights; without them all it has, the cheapest
/// first.
#[test]
fn under_blows_two_protective_powers_are_enough() {
    let lists = [vec![
        power(30, 10, false),
        power(31, 12, false),
        power(32, 14, false),
        power(33, 16, false),
    ]];
    let foe = EntityId::new(9, 0);
    let casts = |lost: i32| {
        let mut rig = Rig::new();
        rig.add(foe, EntityKind::Creature, None);
        let shield = |spell| {
            effect_of(
                spell,
                cotoroid_protocol::EffectKind::ForceShield,
                rig.player,
            )
        };
        let mut events: Vec<CoreEvent> = (30..34).map(shield).collect();
        let mut out = Vec::new();
        for tick in 10..40 {
            if lost > 0 {
                let mut hit = effect_damage(9, lost, foe);
                if let CoreEvent::Damaged { target, .. } = &mut hit {
                    *target = rig.player;
                }
                events.push(hit);
            }
            let answers = fight_answers(rig.player, 95, foe);
            let dec = powered_step(&mut rig, tick, &events, answers, &lists);
            events.clear();
            if let Some((_, spell, ..)) = cast_of(&dec) {
                out.push(spell);
                events.push(CoreEvent::CastCompleted {
                    tick: Tick(tick),
                    action: ActId(1),
                    caster: rig.player,
                    spell,
                    target: Some(rig.player),
                    location: None,
                    spent: 10,
                    force_points: 100,
                    impact_ran: true,
                });
            }
        }
        out
    };
    assert_eq!(casts(0), vec![30, 31, 32, 33]);
    assert_eq!(casts(30), vec![33, 32]);
}

/// A power that costs nothing and reaches others is one for conversations:
/// it is never cast in a fight. One without a reach (a form) is.
#[test]
fn powers_for_conversations_stay_out_of_a_fight() {
    let foe = EntityId::new(9, 0);
    let casts = |range_mm: Option<i64>| {
        let mut rig = Rig::new();
        rig.add(foe, EntityKind::Creature, None);
        let mut mind = power(6, 0, false);
        mind.range_mm = range_mm;
        let lists = [vec![mind]];
        (10..14).any(|tick| {
            let answers = fight_answers(rig.player, 95, foe);
            let dec = powered_step(&mut rig, tick, &[], answers, &lists);
            cast_of(&dec).is_some()
        })
    };
    assert!(casts(None));
    assert!(!casts(Some(22_000)));
}

#[test]
fn force_points_are_kept_back_for_a_heal() {
    let lists = [vec![power(20, 15, true), power(5, 10, false)]];
    let foe = EntityId::new(9, 0);
    let run = |points: i32| {
        let mut rig = Rig::new();
        rig.add(foe, EntityKind::Creature, None);
        let seen = [effect_of(
            5,
            cotoroid_protocol::EffectKind::Heal,
            rig.player,
        )];
        let answers = fight_answers(rig.player, 90, foe);
        powered_step_with(&mut rig, 10, &seen, &answers, &lists, points)
    };
    let few = run(20);
    assert_eq!(cast_of(&few), None, "15 of 20 would leave no heal: {few:?}");
    assert_eq!(few.reasons[0].code, "combat_committed", "{few:?}");
    assert_eq!(cast_of(&run(25)).map(|c| c.1), Some(20));
}

#[test]
fn a_power_seen_healing_is_cast_out_of_a_fight_before_a_medpac() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let lists = [vec![power(5, 10, false)]];
    let seen = [
        classic_refusal(),
        effect_of(5, cotoroid_protocol::EffectKind::Heal, rig.player),
    ];
    let low = heal_results(rig.player, 5, 18, 3);
    let dec = powered_step(&mut rig, 10, &seen, low, &lists);
    assert_eq!(
        cast_of(&dec),
        Some((rig.player, 5, rig.player, QueueMode::Replace)),
        "{dec:?}"
    );
    assert!(!healed(&dec));
}

#[test]
fn a_friendly_power_nobody_has_seen_is_tried_once_on_someone_hurt() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let lists = [vec![power(6, 10, false)]];
    let low = heal_results(rig.player, 5, 18, 3);
    let first = powered_step(&mut rig, 10, &[classic_refusal()], low.clone(), &lists);
    assert_eq!(cast_of(&first).map(|c| c.1), Some(6), "{first:?}");
    let done = [CoreEvent::CastCompleted {
        tick: Tick(100),
        action: ActId(1),
        caster: rig.player,
        spell: 6,
        target: Some(rig.player),
        location: None,
        spent: 10,
        force_points: 10,
        impact_ran: true,
    }];
    let second = rig.step(100, &done, &low);
    assert_eq!(cast_of(&second), None, "tried: {second:?}");
    assert!(healed(&rig.step(600, &[], &low)), "the medpac is next");
}

#[test]
fn a_follower_who_knows_a_heal_takes_the_lead_casts_and_gives_it_back() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let healer = EntityId::new(2, 0);
    rig.add(healer, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![rig.player, healer];
    let lists = [Vec::new(), vec![power(5, 10, false)]];
    let seen = [
        classic_refusal(),
        effect_of(5, cotoroid_protocol::EffectKind::Heal, rig.player),
    ];
    let mut answers = vec![
        hurt_status(rig.player, 5, 18),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
        hurt_status(healer, 18, 18),
    ];
    let dec = powered_step(&mut rig, 10, &seen, answers.clone(), &lists);
    assert!(
        matches!(dec.commands[..], [CoreCommand::SetLeader { actor }] if actor == healer),
        "{dec:?}"
    );
    // The healer leads now and casts at the one who is hurt.
    rig.snapshot.control.leader = Some(healer);
    let swap = answers.remove(0);
    answers.insert(0, hurt_status(healer, 18, 18));
    answers[4] = swap;
    let dec = rig.step(12, &[], &answers);
    assert_eq!(
        cast_of(&dec),
        Some((healer, 5, rig.player, QueueMode::Replace)),
        "{dec:?}"
    );
    let done = [CoreEvent::CastCompleted {
        tick: Tick(100),
        action: ActId(1),
        caster: healer,
        spell: 5,
        target: Some(rig.player),
        location: None,
        spent: 10,
        force_points: 0,
        impact_ran: true,
    }];
    answers[4] = hurt_status(rig.player, 18, 18);
    let dec = rig.step(100, &done, &answers);
    assert!(
        matches!(dec.commands[..], [CoreCommand::SetLeader { actor }] if actor == rig.player),
        "{dec:?}"
    );
}

#[test]
fn a_refused_cast_is_remembered_for_a_while() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    let lists = [vec![power(20, 10, true)]];
    let answers = fight_answers(rig.player, 90, foe);
    assert!(cast_of(&powered_step(&mut rig, 10, &[], answers.clone(), &lists)).is_some());
    let refused = [rejected(
        10,
        cotoroid_protocol::RejectReason::CannotCast(cotoroid_protocol::CastRefusal::NotKnown),
    )];
    let dec = rig.step(12, &refused, &answers);
    assert_eq!(cast_of(&dec), None, "{dec:?}");
    assert_eq!(dec.reasons[0].code, "combat_committed", "{dec:?}");
}

#[test]
fn rest_is_asked_once_when_the_party_is_hurt_and_classic_refuses_it_for_the_whole_run() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let low = heal_results(rig.player, 5, 18, 3);
    let dec = rig.step(10, &[], &low);
    assert_eq!(dec.commands, vec![CoreCommand::Rest], "{dec:?}");
    assert!(healed(&rig.step(11, &[classic_refusal()], &low)));
    // Much later, in another module: still not asked.
    rig.module.module = "m_b".to_string();
    let later = rig.step(50_000, &[], &low);
    assert!(!later.commands.contains(&CoreCommand::Rest), "{later:?}");
}

#[test]
fn a_refusal_that_can_pass_is_asked_again_only_after_a_while() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let low = heal_results(rig.player, 5, 18, 0);
    let mut low_empty = low.clone();
    low_empty[2] = QueryResult::Inventory(Vec::new());
    assert_eq!(
        rig.step(10, &[], &low_empty).commands,
        vec![CoreCommand::Rest]
    );
    let refused = [rejected(
        10,
        cotoroid_protocol::RejectReason::CannotRest(cotoroid_protocol::RestRefusal::HostileInSight),
    )];
    assert!(
        !rig.step(11, &refused, &low_empty)
            .commands
            .contains(&CoreCommand::Rest)
    );
    assert!(
        !rig.step(100, &[], &low_empty)
            .commands
            .contains(&CoreCommand::Rest)
    );
    assert_eq!(
        rig.step(10 + 1_800, &[], &low_empty).commands,
        vec![CoreCommand::Rest]
    );
}

#[test]
fn no_rest_with_a_hostile_near() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    let mut low = heal_results(rig.player, 5, 18, 3);
    low[1] = QueryResult::Affordances(vec![creature_affordance(foe, 25_000, true, true)]);
    let dec = rig.step(10, &[], &low);
    assert!(!dec.commands.contains(&CoreCommand::Rest), "{dec:?}");
}

#[test]
fn force_points_for_a_heal_are_waited_for_within_a_budget() {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"));
    let lists = [vec![power(5, 10, false)]];
    let seen = [
        classic_refusal(),
        effect_of(5, cotoroid_protocol::EffectKind::Heal, rig.player),
    ];
    let mut answers = vec![
        hurt_status(rig.player, 5, 18),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    // Too few points now, enough at most (the sheet says 3 of 20).
    answers.push(QueryResult::CharacterSheet(Some(force_sheet(
        rig.player, 3, 20,
    ))));
    let first = rig.step(9, &seen, &[]);
    assert!(
        first
            .queries
            .iter()
            .any(|q| matches!(q, Query::Powers { .. }))
    );
    let mut with_list = answers.clone();
    with_list.push(QueryResult::Powers(lists[0].clone()));
    let _ = rig.step(9, &seen, &with_list);
    let mut waited = 0;
    for tick in 10..10 + 10_000u64 {
        let dec = rig.step(tick, &[], &answers);
        assert_eq!(cast_of(&dec), None, "{dec:?}");
        if dec.reasons.iter().any(|r| r.code == "rest_wait_force") {
            waited += 1;
        }
    }
    // The first of the budget went on the tick that read the list.
    assert_eq!(waited, 2_999, "bounded per module");
}

#[test]
fn a_reply_chosen_in_this_conversation_goes_behind_the_ones_not_chosen_yet() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.graph = menu_graph(&[0, 7], 3, None);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 3, 7]);
    assert_eq!(chosen_offer(&rig.step(10, &[], &menu_identity())), Some(1));
    assert_eq!(chosen_offer(&rig.step(11, &[], &menu_identity())), Some(0));
    assert_eq!(chosen_offer(&rig.step(12, &[], &menu_identity())), Some(2));
}

#[test]
fn a_menu_that_comes_back_is_left_by_the_reply_that_ends_it() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    let mut graph = PlotGraph::new("test");
    let entry = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e1");
    // Reply 0 leads on and is nearest the destination by the graph; reply 1 ends.
    let on = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    graph.node(NodeKind::DialogueNode, "dlg:test_menu#r1");
    graph.edge(on, EdgeKind::Next, entry, "");
    let module = graph.node(NodeKind::Module, "module:end_m01ab");
    graph.edge(entry, EdgeKind::Leads, module, "");
    rig.graph = graph;
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 1]);
    assert_eq!(chosen_offer(&rig.step(10, &[], &menu_identity())), Some(0));
    for tick in 11..20 {
        // The menu comes back: the reply that ends it, every time it is offered.
        assert_eq!(
            chosen_offer(&rig.step(tick, &[], &menu_identity())),
            Some(1),
            "tick {tick}"
        );
    }
}

/// The replies taken at each visit to a console, until it is left. Its main
/// menu (entry 0) has replies 1 to 4, each to a sub-menu, and 9 to log out;
/// every sub-menu offers 5, back to the main menu, and 9.
fn console_visits(visits: u64) -> Vec<Vec<u32>> {
    let mut rig = Rig::new();
    let mut graph = PlotGraph::new("test");
    let mut node = |n: &str| graph.node(NodeKind::DialogueNode, &format!("dlg:test_menu#{n}"));
    let main = node("e0");
    let mut links = vec![(node("r5"), main)];
    for branch in 1..=4 {
        links.push((node(&format!("r{branch}")), node(&format!("e{branch}0"))));
    }
    node("r9");
    for (from, to) in links {
        graph.edge(from, EdgeKind::Next, to, "");
    }
    rig.graph = graph;
    let console = EntityId::new(7, 0);
    let mut tick = 10;
    let mut all = Vec::new();
    for visit in 1..=visits {
        let (mut entry, mut taken) = (0, Vec::new());
        while taken.last() != Some(&9) && taken.len() < 30 {
            let offered: &[u32] = if entry == 0 {
                &[1, 2, 3, 4, 9]
            } else {
                &[5, 9]
            };
            rig.snapshot = menu_snapshot(rig.player, console, offered);
            rig.snapshot.entities.pop();
            rig.add(console, EntityKind::Placeable, None);
            let dlg = rig
                .snapshot
                .dialogue
                .as_mut()
                .expect("a conversation is open");
            dlg.conversation = ConversationId(visit);
            dlg.entry = entry;
            tick += 1;
            let pick = chosen_offer(&rig.step(tick, &[], &menu_identity_of(visit)))
                .expect("a reply is chosen");
            let reply = offered[pick as usize];
            taken.push(reply);
            entry = if reply == 5 { 0 } else { reply * 10 };
        }
        all.push(taken);
    }
    all
}

#[test]
fn a_console_is_not_left_while_its_main_menu_has_a_reply_not_taken() {
    // At the second visit "back" is long worn out; every branch is read all
    // the same. The visits still end, also once every reply is worn out.
    let visits = console_visits(6);
    for taken in &visits[..2] {
        assert_eq!(taken, &[1, 5, 2, 5, 3, 5, 4, 9], "{visits:?}");
    }
    assert!(visits.iter().all(|v| v.last() == Some(&9)), "{visits:?}");
}

#[test]
fn a_menu_with_no_way_out_is_aborted_once() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    let mut graph = PlotGraph::new("test");
    let entry = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e1");
    let on = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    graph.edge(on, EdgeKind::Next, entry, "");
    rig.graph = graph;
    rig.snapshot = menu_snapshot(rig.player, npc, &[0]);
    let mut aborts = 0;
    let mut picks = 0;
    for tick in 10..30 {
        let dec = rig.step(tick, &[], &menu_identity());
        if matches!(dec.commands[..], [CoreCommand::AbortConversation { .. }]) {
            aborts += 1;
        } else if chosen_offer(&dec).is_some() {
            picks += 1;
        }
    }
    assert_eq!(aborts, 1);
    assert!(picks > 3, "{picks}");
}

#[test]
fn an_upgrade_screen_is_closed() {
    // (route-v45) Read first; a screen that answers nothing is closed.
    let mut rig = Rig::new();
    rig.snapshot.control.context = cotoroid_protocol::PlayContext::UpgradeScreen;
    let dec = rig.step(10, &[], &[]);
    assert!(matches!(dec.queries[..], [Query::UpgradeScreen]), "{dec:?}");
    let dec = rig.step(10, &[], &[QueryResult::UpgradeScreen(None)]);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: rig.player }]
    );
}

#[test]
fn a_swoop_upgrade_screen_gets_the_best_part_per_slot_then_closes() {
    // (v46) Read first; the highest-level part that fits each slot and beats
    // what it holds is equipped once; then the screen is closed.
    use cotoroid_protocol::{SwoopPartView, SwoopSlotView, SwoopUpgradeScreenView};
    let part = |row, group, level| SwoopPartView {
        row,
        group,
        level,
        name: String::new(),
        description: String::new(),
        equipped_in: None,
        held: true,
    };
    let slot = |slot, equipped, level| SwoopSlotView {
        slot,
        equipped,
        level,
    };
    let mut rig = Rig::new();
    rig.snapshot.control.context = cotoroid_protocol::PlayContext::SwoopUpgradeScreen;
    let dec = rig.step(10, &[], &[]);
    assert!(
        matches!(dec.queries[..], [Query::SwoopUpgradeScreen]),
        "{dec:?}"
    );
    let view = SwoopUpgradeScreenView {
        slots: vec![slot(0, 0, 0), slot(1, 0, 0), slot(2, 9, 4)],
        parts: vec![
            part(0, 0, 0),
            part(1, 0, 1),
            part(3, 0, 3),
            part(5, 1, 2),
            part(9, 2, 4),
        ],
    };
    let dec = rig.step(
        10,
        &[],
        &[QueryResult::SwoopUpgradeScreen(Some(view.clone()))],
    );
    assert_eq!(
        dec.commands,
        vec![
            CoreCommand::EquipSwoopPart { slot: 0, row: 3 },
            CoreCommand::EquipSwoopPart { slot: 1, row: 5 },
        ],
        "{dec:?}"
    );
    // Nothing left to order (each is tried once): the screen is closed.
    let dec = rig.step(11, &[], &[QueryResult::SwoopUpgradeScreen(Some(view))]);
    assert_eq!(dec.commands, vec![CoreCommand::CloseSwoopUpgradeScreen]);
    // A screen that answers nothing is closed too.
    let dec = rig.step(12, &[], &[QueryResult::SwoopUpgradeScreen(None)]);
    assert_eq!(dec.commands, vec![CoreCommand::CloseSwoopUpgradeScreen]);
}

fn trigger_rig() -> (Rig, EntityId) {
    let mut rig = Rig::new();
    let trigger = EntityId::new(30, 0);
    let p = Position::new;
    rig.module.polygons.push(cotoroid_protocol::PolygonView {
        entity: trigger,
        points: vec![
            p(5_000, 0, 0),
            p(7_000, 0, 0),
            p(7_000, 2_000, 0),
            p(5_000, 2_000, 0),
        ],
    });
    (rig, trigger)
}

#[test]
fn the_leader_walks_all_the_way_to_a_trigger_before_the_next_goal() {
    let (mut rig, trigger) = trigger_rig();
    let mut second = rig.module.polygons[0].clone();
    second.entity = EntityId::new(31, 0);
    rig.module.polygons.push(second);
    let q = results(rig.player, Vec::new());
    let first = rig.step(10, &[], &q);
    assert_eq!(first.reasons[0].code, "explore_trigger", "{first:?}");
    assert_eq!(first.goal.as_ref().and_then(|g| g.entity_id), Some(trigger));
    // Walking: nothing new is ordered, and the second trigger waits.
    rig.snapshot.entities[0].target = Some(Position::new(6_000, 1_000, 0));
    let walking = rig.step(11, &[], &q);
    assert_eq!(walking.reasons[0].code, "explore_walk", "{walking:?}");
    assert!(walking.commands.is_empty());
    // There: the next trigger.
    rig.snapshot.entities[0].position = Position::new(6_000, 1_000, 0);
    let next = rig.step(40, &[], &q);
    assert_eq!(next.reasons[0].code, "explore_trigger", "{next:?}");
    assert_eq!(
        next.goal.as_ref().and_then(|g| g.entity_id),
        Some(EntityId::new(31, 0))
    );
}

#[test]
fn a_walk_to_a_trigger_gives_up_in_the_end() {
    let (mut rig, _) = trigger_rig();
    let q = results(rig.player, Vec::new());
    let _ = rig.step(10, &[], &q);
    // (route-v67) Still under way, however far it is.
    rig.snapshot.entities[0].target = Some(Position::new(6_000, 1_000, 0));
    let dec = rig.step(10 + 5_999, &[], &q);
    assert_eq!(dec.reasons[0].code, "explore_walk", "{dec:?}");
    let dec = rig.step(10 + 6_000, &[], &q);
    assert_ne!(dec.reasons[0].code, "explore_walk", "{dec:?}");
}

#[test]
fn a_walk_to_a_trigger_with_no_way_there_ends_after_five_orders() {
    let (mut rig, _) = trigger_rig();
    let q = results(rig.player, Vec::new());
    let _ = rig.step(10, &[], &q);
    // The leader has no target after each order: the way is shut.
    for tick in 11..=15 {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(dec.reasons[0].code, "explore_walk", "tick {tick}: {dec:?}");
        assert_eq!(dec.commands.len(), 1, "tick {tick}: {dec:?}");
    }
    let dec = rig.step(16, &[], &q);
    assert_ne!(dec.reasons[0].code, "explore_walk", "{dec:?}");
}

#[test]
fn with_nothing_left_the_module_is_looked_at_again_only_after_something_changed() {
    let mut rig = Rig::new();
    let q = results(rig.player, Vec::new());
    assert_eq!(rig.step(10, &[], &q).reasons[0].code, "idle_wait");
    assert_eq!(rig.step(11, &[], &q).reasons[0].code, "idle_wait");
    assert_eq!(
        rig.step(12, &[died(12, EntityId::new(40, 0))], &q).reasons[0].code,
        "look_again"
    );
}

#[test]
fn a_creature_is_not_talked_to_again_while_the_world_is_as_it_was() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.add(npc, EntityKind::Creature, None);
    rig.module.entities.push(EntityDescriptor {
        id: npc,
        kind: EntityKind::Creature,
        tag: Some("npc".to_string()),
        template: Some("npc".to_string()),
        model: None,
        head: None,
        git_index: Some(3),
        sound_audio: None,
    });
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 3_000, false, true)],
    );
    assert_eq!(rig.step(10, &[], &q).reasons[0].code, "talk_npc");
    // Back in the module later: entity memories were cleared, the mark was not.
    rig.module.module = "other".to_string();
    let _ = rig.step(20, &[], &results(rig.player, Vec::new()));
    rig.module.module = "end_m01aa".to_string();
    let again = rig.step(30, &[], &q);
    assert_ne!(again.reasons[0].code, "talk_npc", "{again:?}");
    // Something changes: it may have more to say.
    let after = rig.step(31, &[died(31, EntityId::new(40, 0))], &q);
    assert_eq!(after.reasons[0].code, "talk_npc", "{after:?}");
}

// ---- Attack-effectiveness hints (policy option `act_on_hints`) ----

use cotoroid_protocol::{
    EffectivenessView, EquipRefusal, HintAlternative, HintAttack, HintVerdict,
};

fn hint(
    actor: EntityId,
    target: EntityId,
    verdict: HintVerdict,
    better: Option<HintAlternative>,
) -> QueryResult {
    QueryResult::AttackEffectiveness(Ok(EffectivenessView {
        actor,
        target,
        attack: HintAttack::Weapon { mode: None },
        verdict,
        reasons: Vec::new(),
        removed_percent: if verdict == HintVerdict::Wasted {
            100
        } else {
            0
        },
        incoming: None,
        expected: None,
        better,
    }))
}

fn hint_rig(act: bool) -> Rig {
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new("end_m01ab").with_act_on_hints(act);
    rig.snapshot.entities[0].in_combat = true;
    rig
}

fn equip_command(dec: &Decision) -> Option<ItemId> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::Equip { item, .. } => Some(*item),
        _ => None,
    })
}

#[test]
fn a_wasted_verdict_is_recorded_and_changes_no_command_with_the_flag_off() {
    let mut rig = hint_rig(false);
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let better = Some(HintAlternative::Weapon { item: ItemId(77) });
    let mut q = fighting_results(rig.player, foe, None);
    let plain = rig.step(10, &[], &q);
    let mut rig = hint_rig(false);
    rig.add(foe, EntityKind::Creature, None);
    q.push(hint(rig.player, foe, HintVerdict::Wasted, better));
    let hinted = rig.step(10, &[], &q);
    assert_eq!(hinted.commands, plain.commands);
    assert_eq!(hinted.commands, vec![attack(rig.player, foe)]);
    assert!(
        hinted
            .reasons
            .iter()
            .any(|r| r.code == "ineffective_attack"),
        "{:?}",
        hinted.reasons
    );
    assert!(plain.reasons.iter().all(|r| r.code != "ineffective_attack"));
}

#[test]
fn a_full_verdict_adds_no_reason() {
    let mut rig = hint_rig(true);
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let mut q = fighting_results(rig.player, foe, None);
    q.push(hint(rig.player, foe, HintVerdict::Full, None));
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, foe)]);
    assert!(dec.reasons.iter().all(|r| r.code != "ineffective_attack"));
}

#[test]
fn with_the_flag_on_a_wasted_attack_equips_the_better_weapon() {
    let mut rig = hint_rig(true);
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let mut q = fighting_results(rig.player, foe, None);
    q.push(hint(
        rig.player,
        foe,
        HintVerdict::Wasted,
        Some(HintAlternative::Weapon { item: ItemId(77) }),
    ));
    let dec = rig.step(10, &[], &q);
    assert_eq!(equip_command(&dec), Some(ItemId(77)), "{dec:?}");
    assert!(dec.reasons.iter().any(|r| r.code == "ineffective_attack"));
    // The weapon is in hand: the attack is ordered again.
    let q = fighting_results(rig.player, foe, None);
    let next = rig.step(11, &[], &q);
    assert_eq!(next.commands, vec![attack(rig.player, foe)], "{next:?}");
}

/// (route-v88) A shield that soaks the whole attack is answered with the
/// weapon the game suggests, the option on or off.
#[test]
fn a_shield_that_soaks_the_attack_gets_the_better_weapon() {
    for (percent, verdict, swaps) in [
        (100, HintVerdict::Wasted, true),
        (66, HintVerdict::Reduced, true),
        (30, HintVerdict::Reduced, false),
    ] {
        let mut rig = hint_rig(false);
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        let mut soaked = hint(
            rig.player,
            foe,
            verdict,
            Some(HintAlternative::Weapon { item: ItemId(77) }),
        );
        if let QueryResult::AttackEffectiveness(Ok(v)) = &mut soaked {
            v.removed_percent = percent;
            v.reasons
                .push(cotoroid_protocol::HintReason::Shield { damage_type: 4096 });
        }
        let mut q = fighting_results(rig.player, foe, None);
        q.push(soaked);
        let dec = rig.step(10, &[], &q);
        assert_eq!(equip_command(&dec), swaps.then_some(ItemId(77)), "{dec:?}");
    }
}

/// (route-v89) A leader who fights with an empty hand takes the weapon the
/// hint names, however little the target takes off the blows.
#[test]
fn an_empty_handed_leader_takes_the_better_weapon() {
    for (bare_known, swaps) in [(true, true), (false, false)] {
        let mut rig = hint_rig(false);
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        let mut q = fighting_results(rig.player, foe, None);
        if bare_known {
            q.push(QueryResult::Equipment(Vec::new()));
        }
        q.push(hint(
            rig.player,
            foe,
            HintVerdict::Reduced,
            Some(HintAlternative::Weapon { item: ItemId(77) }),
        ));
        let dec = rig.step(10, &[], &q);
        assert_eq!(equip_command(&dec), swaps.then_some(ItemId(77)), "{dec:?}");
    }
}

#[test]
fn with_the_flag_on_a_wasted_attack_turns_to_another_hostile() {
    let mut rig = hint_rig(true);
    let wasted = EntityId::new(8, 0);
    let fine = EntityId::new(9, 0);
    rig.add(wasted, EntityKind::Creature, None);
    rig.add(fine, EntityKind::Creature, None);
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(vec![
            creature_affordance(wasted, 4000, true, true),
            creature_affordance(fine, 6000, true, true),
        ]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
        hint(rig.player, wasted, HintVerdict::Wasted, None),
        hint(rig.player, fine, HintVerdict::Full, None),
    ];
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, fine)], "{dec:?}");
    assert!(dec.reasons.iter().any(|r| r.code == "ineffective_attack"));
}

#[test]
fn a_refused_hint_equip_is_not_tried_again() {
    let mut rig = hint_rig(true);
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    let mut q = fighting_results(rig.player, foe, None);
    q.push(hint(
        rig.player,
        foe,
        HintVerdict::Wasted,
        Some(HintAlternative::Weapon { item: ItemId(77) }),
    ));
    assert_eq!(equip_command(&rig.step(10, &[], &q)), Some(ItemId(77)));
    let refused = CoreEvent::CommandResult {
        tick: Tick(11),
        id: CommandId(11),
        outcome: CommandOutcome::Rejected(RejectReason::CannotEquip(EquipRefusal::NotProficient)),
    };
    let again = rig.step(11, &[refused], &q);
    assert_eq!(equip_command(&again), None, "{again:?}");
    assert_eq!(again.commands, vec![attack(rig.player, foe)]);
}

// ---- the goal plan (route-v21) -----------------------------------------------

fn goal_rig(plan: &str) -> Rig {
    let mut rig = Rig::new();
    let plan = cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan");
    rig.policy = RoutePolicy::new("end_m01ab").with_goals(plan);
    rig.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
    rig
}

fn tagged_creature(rig: &mut Rig, id: EntityId, tag: &str) {
    rig.module.entities.push(EntityDescriptor {
        id,
        kind: EntityKind::Creature,
        tag: Some(tag.to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(id, EntityKind::Creature, None);
}

fn goal_order(dec: &Decision, who: EntityId) -> bool {
    dec.goal.as_ref().is_some_and(|g| g.kind == "goal")
        && dec
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == who))
}

#[test]
fn a_goal_plan_heads_for_the_module_of_its_current_milestone() {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second module:syn_other\nmain third module:syn_last\n",
    );
    assert_eq!(rig.policy.destination(), "end_m01ab");
    rig.step(10, &[], &results(rig.player, Vec::new()));
    // The rig stands in the first milestone's module: the second is current.
    assert_eq!(rig.policy.current_goal(), Some("second"));
    assert_eq!(rig.policy.destination(), "syn_other");
    assert!(
        rig.policy
            .goal_facts()
            .is_some_and(|f| f.modules.contains("end_m01aa"))
    );
    // A milestone reached by the facts moves the destination on.
    rig.module.module = "syn_other".to_string();
    rig.step(20, &[], &results(rig.player, Vec::new()));
    assert_eq!(rig.policy.current_goal(), Some("third"));
    assert_eq!(rig.policy.destination(), "syn_last");
}

#[test]
fn a_hinted_creature_is_talked_to_before_anything_else_out_of_combat() {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc\nmain third gameend\n",
    );
    let npc = EntityId::new(20, 0);
    let other = EntityId::new(21, 0);
    tagged_creature(&mut rig, npc, "Syn_NPC");
    tagged_creature(&mut rig, other, "syn_bystander");
    let q = results(
        rig.player,
        vec![
            creature_affordance(other, 1000, false, true),
            creature_affordance(npc, 5000, false, true),
        ],
    );
    let dec = rig.step(10, &[], &q);
    assert!(
        goal_order(&dec, npc),
        "{:?} {:?}",
        dec.commands,
        dec.reasons
    );
    assert_eq!(dec.reasons[0].code, "goal_changed");
    assert_eq!(dec.reasons[1].code, "goal_hint");
}

#[test]
fn a_hostile_or_dead_hinted_creature_is_not_ordered_by_the_hint() {
    let mut rig =
        goal_rig("main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc\n");
    let npc = EntityId::new(20, 0);
    tagged_creature(&mut rig, npc, "syn_npc");
    let hostile = results(rig.player, vec![creature_affordance(npc, 5000, true, true)]);
    let dec = rig.step(10, &[], &hostile);
    assert!(!goal_order(&dec, npc), "{:?}", dec.reasons);

    let mut rig =
        goal_rig("main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc\n");
    tagged_creature(&mut rig, npc, "syn_npc");
    rig.snapshot.entities.last_mut().unwrap().dead = true;
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 5000, false, true)],
    );
    let dec = rig.step(10, &[], &q);
    assert!(!goal_order(&dec, npc), "{:?}", dec.reasons);
}

/// (route-v165) Somebody else's scene that takes the leader off on the way to a
/// hinted target does not use up the target's tries; its own conversation does.
#[test]
fn a_scene_on_the_way_to_a_hinted_target_costs_it_no_try() {
    let orders = |own: bool| {
        let mut rig =
            goal_rig("main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc\n");
        let npc = EntityId::new(20, 0);
        let crew = EntityId::new(21, 0);
        tagged_creature(&mut rig, npc, "syn_npc");
        let q = results(
            rig.player,
            vec![creature_affordance(npc, 5000, false, true)],
        );
        let owner = ScriptObject::Entity(if own { npc } else { crew });
        let mut ordered = 0;
        for n in 1..40u64 {
            let scene = [CoreEvent::DialogueStarted {
                tick: Tick(n * 200),
                conversation: ConversationId(n),
                dialogue: "syn_scene".to_string(),
                owner,
                listener: Some(rig.player),
                kind: DialogueKind::Cinematic,
                source: cotoroid_protocol::DialogueStartSource::Action { caller: owner },
            }];
            if goal_order(&rig.step(n * 200, &scene, &q), npc) {
                ordered += 1;
            }
        }
        ordered
    };
    assert_eq!(orders(true), 2, "its own conversations are its tries");
    assert_eq!(orders(false), 6, "four scenes forgiven, then its two tries");
}

#[test]
fn a_hinted_creature_stops_being_ordered_after_its_tries_until_a_plan_fact_changes() {
    let mut rig =
        goal_rig("main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc\n");
    let npc = EntityId::new(20, 0);
    tagged_creature(&mut rig, npc, "syn_npc");
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 5000, false, true)],
    );
    let mut ordered = 0;
    let mut tick = 10;
    for _ in 0..6 {
        let dec = rig.step(tick, &[], &q);
        if goal_order(&dec, npc) {
            ordered += 1;
        }
        tick += 200;
    }
    assert_eq!(ordered, 2, "HINT_TRIES orders while the world is unchanged");
    // Another change of the world (a door opened, a conversation held) does
    // not count: the first hinted target would starve the others.
    let opened = [CoreEvent::OpenStateChanged {
        tick: Tick(tick - 1),
        entity: EntityId::new(31, 0),
        open: true,
        by: None,
    }];
    let dec = rig.step(tick, &opened, &q);
    assert!(!goal_order(&dec, npc), "a door opening is no new plan fact");
    tick += 200;
    // A plan fact changed (a journal state): it is tried again.
    let learnt = [CoreEvent::JournalUpdated {
        tick: Tick(tick - 1),
        quest: "syn_other".to_string(),
        state: 10,
        previous: None,
        source: cotoroid_protocol::JournalSource::Dialogue,
    }];
    let dec = rig.step(tick, &learnt, &q);
    assert!(
        goal_order(&dec, npc),
        "{:?} {:?}",
        dec.commands,
        dec.reasons
    );
}

fn sets_smart(dec: &Decision) -> bool {
    dec.commands.iter().any(|c| {
        matches!(
            c,
            CoreCommand::SetPartyTactics {
                tactics: cotoroid_protocol::PartyTactics::Smart
            }
        )
    })
}

#[test]
fn the_companions_are_set_to_smart_once() {
    let mut rig = Rig::new();
    rig.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Classic;
    assert_eq!(
        rig.snapshot.party_tactics,
        cotoroid_protocol::PartyTactics::Classic
    );
    let q = results(rig.player, Vec::new());
    let first = rig.step(10, &[], &q);
    assert!(sets_smart(&first), "{:?}", first.reasons);
    // The snapshot has not caught up yet: it is not asked again.
    let second = rig.step(11, &[], &q);
    assert!(!sets_smart(&second));

    let mut smart = Rig::new();
    smart.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
    assert!(!sets_smart(&smart.step(10, &[], &q)));
}

// ---- @nowear and @use hints (route-v21) ---------------------------------------

const NOWEAR_PLAN: &str =
    "main first module:end_m01aa\nmain second journal:syn_q>=10 @nowear:disguise\n";

fn unequips(dec: &Decision) -> Option<(EntityId, cotoroid_protocol::ItemId)> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::Unequip { actor, item } => Some((*actor, *item)),
        _ => None,
    })
}

#[test]
fn a_nowear_hint_takes_the_item_off_out_of_combat_only() {
    let mut rig = goal_rig(NOWEAR_PLAN);
    let q = gear_results(
        rig.player,
        Vec::new(),
        vec![EquippedView {
            slot: 1,
            item: tagged(51, "Disguise", &[1]),
        }],
    );
    let dec = rig.step(10, &[], &q);
    assert_eq!(unequips(&dec), Some((rig.player, ItemId(51))), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "goal_changed");
    assert_eq!(dec.reasons[1].code, "goal_nowear");

    // In combat it stays on.
    let mut rig = goal_rig(NOWEAR_PLAN);
    rig.snapshot.entities[0].in_combat = true;
    let dec = rig.step(10, &[], &q);
    assert_eq!(unequips(&dec), None, "{dec:?}");

    // A tag the milestone does not name stays on.
    let mut rig = goal_rig(NOWEAR_PLAN);
    let other = gear_results(
        rig.player,
        Vec::new(),
        vec![EquippedView {
            slot: 1,
            item: tagged(52, "armour", &[1]),
        }],
    );
    assert_eq!(unequips(&rig.step(10, &[], &other)), None);
}

#[test]
fn a_nowear_item_is_not_put_back_on_by_the_worn_test_or_armour_rules() {
    // The worn test: the scripts of this module read slot 1 for "disguise".
    let mut rig = goal_rig(NOWEAR_PLAN);
    rig.graph = worn_test_graph("end_m01aa", "disguise", 1);
    let q = gear_results(
        rig.player,
        vec![tagged(50, "Disguise", &[1])],
        vec![EquippedView {
            slot: 1,
            item: tagged(51, "armour", &[1]),
        }],
    );
    let dec = rig.step(10, &[], &q);
    assert_ne!(
        dec.reasons.first().map(|r| r.code.as_str()),
        Some("wear_tested_item"),
        "{dec:?}"
    );
    assert_eq!(equip_slot(&dec), None, "{dec:?}");
    // Without the hint it is worn (control).
    let mut plain = Rig::new();
    plain.graph = worn_test_graph("end_m01aa", "disguise", 1);
    let dec = plain.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "wear_tested_item");

    // The armour rule: a better pack armour tagged "disguise" is not worn.
    let mut rig = goal_rig(NOWEAR_PLAN);
    let armour = |rig: &Rig| {
        let mut a = armor_results(rig, true, 3, true);
        for r in &mut a {
            if let QueryResult::Inventory(items) = r {
                items[0].tag = "disguise".to_string();
            }
        }
        a
    };
    let known = armour(&rig);
    let first = rig.step(10, &[], &known);
    let second = rig.step(11, &[], &known);
    for dec in [first, second] {
        assert_eq!(equip_slot(&dec), None, "{dec:?}");
        assert_ne!(dec.reasons[0].code, "equip_better_armor");
    }
}

#[test]
fn a_use_hint_tries_an_unavailable_object_but_a_talk_hint_does_not() {
    use cotoroid_protocol::{LockKind, RejectReason};
    let blocked = Some(RejectReason::InputLocked(LockKind::NoClicks));

    let mut rig =
        goal_rig("main first module:end_m01aa\nmain second journal:syn_q>=10 @use:syn_gate\n");
    let door = EntityId::new(30, 0);
    rig.module.entities.push(EntityDescriptor {
        id: door,
        kind: EntityKind::Door,
        tag: Some("syn_gate".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(door, EntityKind::Door, Some(false));
    let mut aff = locked_door_affordance(door);
    aff.unavailable = blocked;
    let dec = rig.step(10, &[], &results(rig.player, vec![aff]));
    assert!(
        goal_order(&dec, door),
        "{:?} {:?}",
        dec.commands,
        dec.reasons
    );

    let mut rig =
        goal_rig("main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc\n");
    let npc = EntityId::new(20, 0);
    tagged_creature(&mut rig, npc, "syn_npc");
    let mut aff = creature_affordance(npc, 5000, false, true);
    aff.unavailable = blocked;
    let dec = rig.step(10, &[], &results(rig.player, vec![aff]));
    assert!(!goal_order(&dec, npc), "{:?}", dec.reasons);
}

/// (route-v95) Of several objects with the hint's tag the nearest is used; a
/// template name picks one of them.
#[test]
fn a_use_hint_takes_the_nearest_of_its_tag_or_the_named_template() {
    let (far, near) = (EntityId::new(30, 0), EntityId::new(31, 0));
    for (hint, expected) in [("syn_term", near), ("syn_panel_a", far)] {
        let mut rig = goal_rig(&format!(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 @use:{hint}\n"
        ));
        let mut affs = Vec::new();
        for (id, template, x) in [(far, "syn_panel_a", 60_000), (near, "syn_panel_b", 11_000)] {
            rig.module.entities.push(EntityDescriptor {
                id,
                kind: EntityKind::Placeable,
                tag: Some("syn_term".to_string()),
                template: Some(template.to_string()),
                model: None,
                head: None,
                git_index: None,
                sound_audio: None,
            });
            rig.add(id, EntityKind::Placeable, None);
            if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == id) {
                e.position = Position::new(x, 0, 0);
            }
            affs.push(Affordance {
                distance_mm: x.unsigned_abs(),
                action: Some(DefaultAction::Use),
                ..chest_affordance(id)
            });
        }
        let dec = rig.step(10, &[], &results(rig.player, affs));
        assert!(goal_order(&dec, expected), "{hint}: {:?}", dec.reasons);
    }
}

// ---- Pazaak and side-goal budgets (route-v21) ----------------------------------

#[test]
fn a_pazaak_match_is_given_up_and_not_spammed() {
    let mut rig = Rig::new();
    let q = results(rig.player, Vec::new());
    // Outside Pazaak the rule does nothing.
    let dec = rig.step(10, &[], &q);
    assert!(!dec.commands.contains(&CoreCommand::PazaakQuit));

    rig.snapshot.control.context = cotoroid_protocol::PlayContext::Pazaak;
    let first = rig.step(100, &[], &q);
    assert_eq!(first.commands, vec![CoreCommand::PazaakQuit]);
    assert_eq!(first.reasons[0].code, "pazaak_quit");
    // The match is still open: the bot waits, no command.
    for at in [101, 130, 159] {
        let dec = rig.step(at, &[], &q);
        assert!(
            !dec.commands.contains(&CoreCommand::PazaakQuit),
            "tick {at}"
        );
    }
    // After the wait it quits again.
    let again = rig.step(160, &[], &q);
    assert_eq!(again.commands, vec![CoreCommand::PazaakQuit]);
}

#[test]
fn a_side_milestone_is_given_up_after_its_budget() {
    let mut rig = goal_rig(
        "main a module:end_m01aa\nside s journal:x=1 @at:syn_o1\nmain b module:syn_o2 @at:syn_o2\n",
    );
    let q = results(rig.player, Vec::new());
    rig.step(10, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    assert_eq!(rig.policy.destination(), "syn_o1");
    // Not arrived: the travel budget (30,000 from the start) applies.
    rig.step(15_010, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    rig.step(30_009, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    rig.step(30_010, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("b"));
    assert_eq!(rig.policy.destination(), "syn_o2");
}

// ---- route-v22 ----------------------------------------------------------------

const SIDE_PLAN: &str =
    "main a module:end_m01aa\nside s journal:x=1 @at:syn_o1\nmain b module:syn_o2 @at:syn_o2\n";

#[test]
fn a_side_milestone_has_its_on_site_budget_from_the_arrival() {
    let mut rig = goal_rig(SIDE_PLAN);
    let q = results(rig.player, Vec::new());
    rig.step(10, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    // The road takes 20,000 ticks: more than the on-site budget, less than
    // the travel one.
    rig.step(20_000, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    rig.module.module = "syn_o1".to_string();
    rig.step(20_100, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    // (route-v155) Something new keeps happening there, else the step is given
    // up sooner.
    for tick in (22_000..35_000).step_by(2_000) {
        let earned = experience(rig.player, tick);
        rig.step(tick, &[earned], &q);
    }
    rig.step(35_099, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    rig.step(35_100, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("b"));
}

#[test]
fn a_side_milestone_not_reached_is_given_up_after_the_travel_budget() {
    let mut rig = goal_rig(SIDE_PLAN);
    let q = results(rig.player, Vec::new());
    rig.step(10, &[], &q);
    rig.step(30_009, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    rig.step(30_010, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("b"));
}

fn has_reason(dec: &Decision, code: &str) -> bool {
    dec.reasons.iter().any(|r| r.code == code)
}

#[test]
fn a_change_of_milestone_is_noted_on_the_decision_of_that_tick_only() {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second module:syn_other\nmain third module:syn_last\n",
    );
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "goal_changed", "{:?}", dec.reasons);
    assert!(dec.reasons[0].explanation.contains("second"));
    let dec = rig.step(11, &[], &q);
    assert!(!has_reason(&dec, "goal_changed"), "{:?}", dec.reasons);
    rig.module.module = "syn_other".to_string();
    let dec = rig.step(20, &[], &q);
    assert_eq!(dec.reasons[0].code, "goal_changed", "{:?}", dec.reasons);
    assert!(dec.reasons[0].explanation.contains("third"));
    let dec = rig.step(21, &[], &q);
    assert!(!has_reason(&dec, "goal_changed"), "{:?}", dec.reasons);
}

/// A rig whose bot has entered `end_m01ab` twice, the second time now, with a
/// talkable creature near and the milestone's target elsewhere.
fn travel_rig(plan: &str) -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = goal_rig(plan);
    rig.module.module = "end_m01ab".to_string();
    let q0 = results(rig.player, Vec::new());
    rig.step(10, &[], &q0);
    rig.module.module = "syn_mid".to_string();
    rig.step(20, &[], &q0);
    rig.module.module = "end_m01ab".to_string();
    rig.step(30, &[], &q0);
    let npc = EntityId::new(7, 0);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(rig.player, vec![talk_affordance(npc)]);
    (rig, npc, q)
}

#[test]
fn a_side_goal_on_the_road_through_a_known_module_skips_the_talk() {
    let (mut rig, _npc, q) =
        travel_rig("side s journal:x=1 @at:syn_far\nmain b module:syn_far2 @at:syn_far2\n");
    let dec = rig.step(40, &[], &q);
    assert!(!has_reason(&dec, "talk_npc"), "{:?}", dec.reasons);
}

#[test]
fn a_main_goal_on_the_road_still_stops_to_talk() {
    let (mut rig, _npc, q) = travel_rig("main m journal:x=1 @at:syn_far\n");
    let dec = rig.step(40, &[], &q);
    assert!(has_reason(&dec, "talk_npc"), "{:?}", dec.reasons);
}

#[test]
fn a_side_goal_in_a_module_visited_once_still_stops_to_talk() {
    let mut rig = goal_rig("side s journal:x=1 @at:syn_far\nmain b module:syn_far2 @at:syn_far2\n");
    let npc = EntityId::new(7, 0);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(rig.player, vec![talk_affordance(npc)]);
    let dec = rig.step(10, &[], &q);
    assert!(has_reason(&dec, "talk_npc"), "{:?}", dec.reasons);
}

// A cure for poison is used on a poisoned leader.

const CURE: ItemId = ItemId(101);

fn cure_results(player: EntityId) -> Vec<QueryResult> {
    let mut q = heal_results(player, 50, 50, 1);
    q.retain(|r| !matches!(r, QueryResult::Inventory(_) | QueryResult::ItemOptions(_)));
    q.push(QueryResult::Inventory(vec![ItemView {
        item: CURE,
        base_item: 1,
        stack: 2,
        tag: "syn_cure".to_string(),
        equip_slots: 0,
        usable: true,
        text: cotoroid_protocol::ItemText::default(),
    }]));
    q.push(QueryResult::ItemOptions(Some(ItemOptionsView {
        item: CURE,
        activation_power: Some(1),
        raw_talent_category: Some(0x1048),
        use_category: ItemUseCategory::HealingItem,
        legal_target_kinds: LegalTargetKinds {
            self_target: true,
            creature: true,
            placeable: false,
            door: false,
            item: false,
        },
        charges: None,
        stack_size: 2,
        equipment: Vec::new(),
    })));
    q
}

fn poison_event(tick: u64, target: EntityId, applied: bool) -> CoreEvent {
    use cotoroid_protocol::{EffectEnd, EffectKind};
    if applied {
        CoreEvent::EffectApplied {
            tick: Tick(tick),
            target,
            effect: 9,
            kind: EffectKind::Poison,
            values: vec![0, 1],
            creator: None,
            spell: -1,
            duration: cotoroid_protocol::EffectDuration::Temporary,
            expires: None,
        }
    } else {
        CoreEvent::EffectRemoved {
            tick: Tick(tick),
            target,
            effect: 9,
            kind: EffectKind::Poison,
            reason: EffectEnd::Expired,
        }
    }
}

fn cure_use(dec: &Decision) -> Option<(EntityId, ItemId, EntityId)> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::UseItem {
            actor,
            item,
            target,
            ..
        } => Some((*actor, *item, *target)),
        _ => None,
    })
}

#[test]
fn a_poisoned_leader_is_given_a_cure_until_the_poison_ends() {
    let mut rig = Rig::new();
    let q = cure_results(rig.player);
    // Seen once so the pack's options are cached; no poison yet: no cure.
    let dec = rig.step(5, &[], &q);
    assert!(!has_reason(&dec, "cure_poison"), "{:?}", dec.reasons);
    let dec = rig.step(10, &[poison_event(9, rig.player, true)], &q);
    assert!(has_reason(&dec, "cure_poison"), "{:?}", dec.reasons);
    assert_eq!(cure_use(&dec), Some((rig.player, CURE, rig.player)));
    assert!(matches!(
        dec.commands[0],
        CoreCommand::UseItem {
            queue: QueueMode::Free,
            ..
        }
    ));
    // The poison ends: nothing more is used, however long we wait.
    let dec = rig.step(2_000, &[poison_event(1_999, rig.player, false)], &q);
    assert!(!has_reason(&dec, "cure_poison"), "{:?}", dec.reasons);
    let dec = rig.step(4_000, &[], &q);
    assert!(!has_reason(&dec, "cure_poison"), "{:?}", dec.reasons);
}

#[test]
fn a_poisoned_leader_without_a_cure_in_the_pack_is_left_alone() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 50, 50, 3);
    let dec = rig.step(10, &[poison_event(9, rig.player, true)], &q);
    assert!(!has_reason(&dec, "cure_poison"), "{:?}", dec.reasons);
}

// A hinted conversation prefers the reply nearer the milestone's journal entry.

fn hinted_menu_rig(plan: &str) -> Rig {
    let mut rig = goal_rig(plan);
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 5]);
    rig.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
    rig.module.entities.push(EntityDescriptor {
        id: npc,
        kind: EntityKind::Creature,
        tag: Some("Syn_Host".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    // Reply 0 (offered first) leads to another quest's entry; reply 5 leads,
    // one line on, to the entry of the quest the milestone reads.
    let mut graph = PlotGraph::new("test");
    let r0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    let e0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    let other = graph.node(NodeKind::JournalEntry, "journal:syn_other#10");
    graph.edge(r0, EdgeKind::Next, e0, "");
    graph.edge(e0, EdgeKind::SetsJournal, other, "");
    let r5 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r5");
    let e5 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e5");
    let quest = graph.node(NodeKind::JournalEntry, "journal:syn_q#10");
    graph.edge(r5, EdgeKind::Next, e5, "");
    graph.edge(e5, EdgeKind::SetsJournal, quest, "");
    rig.graph = graph;
    rig
}

#[test]
fn a_hinted_conversation_takes_the_reply_that_leads_to_the_milestones_journal() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_host\nmain third gameend\n",
    );
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}

#[test]
fn a_conversation_not_hinted_keeps_the_ordinary_reply_order() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_somebody_else\nmain third gameend\n",
    );
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(0), "{dec:?}");
}

// ---- route-v23 ----------------------------------------------------------------

#[test]
fn a_party_member_outside_the_four_metre_blast_allows_the_grenade() {
    // A 4 m blast. A party member 5 m from the middle of the
    // group is outside it (and the half-metre margin), so the throw goes ahead.
    let (mut rig, q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 0), (10, 10500, 0)], true);
    let mate = EntityId::new(3, 0);
    rig.add(mate, EntityKind::Creature, None);
    if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == mate) {
        e.position = Position::new(10500, 5000, 0);
    }
    rig.snapshot.control.party.push(mate);
    assert!(thrown_at(&rig.step(10, &[], &q)).is_some());
}

#[test]
fn a_party_member_inside_the_blast_margin_still_forbids_the_grenade() {
    let (mut rig, q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 0)], true);
    let mate = EntityId::new(3, 0);
    rig.add(mate, EntityKind::Creature, None);
    if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == mate) {
        e.position = Position::new(10500, 4000, 0);
    }
    rig.snapshot.control.party.push(mate);
    // (route-v94) Not at the middle of the group: past it, clear of the friend.
    let at = thrown_at(&rig.step(10, &[], &q)).expect("a throw past the group");
    let far = |x: i64, y: i64| ((at.x_mm - x).pow(2) + (at.y_mm - y).pow(2)).isqrt();
    assert!(far(10_500, 4_000) > 4_500, "{at:?}");
    assert!(far(10_000, 0) <= 3_500 && far(11_000, 0) <= 3_500, "{at:?}");
}

#[test]
fn a_store_sells_the_bot_up_to_thirty_healing_units() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let medpac = ItemId(900);
    let q = store_results(
        rig.player,
        Vec::new(),
        vec![stock_options(medpac, ItemUseCategory::HealingItem)],
    );
    // Credits for forty, but the bot stops at its target of thirty (route-v33).
    let ev = [store_opened(store, 4000, false, vec![(medpac, 100)])];
    let dec = rig.step(10, &ev, &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Buy {
            actor: rig.player,
            store,
            item: medpac,
            count: 30,
        }],
        "{dec:?}"
    );
}

/// (route-v125) A store that opens again at once does not sell the target
/// twice: the healing just bought is read before it is counted.
#[test]
fn healing_bought_a_moment_ago_counts_at_the_next_store() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let (medpac, bought) = (ItemId(900), ItemId(950));
    let pack = vec![ItemView {
        usable: true,
        stack: 30,
        ..pack_item(bought.0, &[])
    }];
    let q = store_results(
        rig.player,
        pack.clone(),
        vec![stock_options(medpac, ItemUseCategory::HealingItem)],
    );
    let ev = [store_opened(store, 4000, false, vec![(medpac, 100)])];
    let dec = rig.step(10, &ev, &q);
    assert!(dec.commands.is_empty(), "{dec:?}");
    assert!(
        dec.queries.iter().any(|q| matches!(
            q,
            Query::ItemOptions { item, .. } if *item == bought
        )),
        "{dec:?}"
    );
    // It heals: the stock of thirty is full, and the window is closed.
    let q = store_results(
        rig.player,
        pack,
        vec![stock_options(bought, ItemUseCategory::HealingItem)],
    );
    let closed = (11..14)
        .map(|t| rig.step(t, &[], &q))
        .find_map(|d| (!d.commands.is_empty()).then_some(d.commands));
    assert_eq!(
        closed,
        Some(vec![CoreCommand::CloseStore { actor: rig.player }])
    );
}

// ---- route-v24: walk into a trigger before talking ---------------------------

fn go_rig() -> (Rig, EntityId, EntityId) {
    go_rig_of(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @go:Syn_Spawn @talk:syn_npc\nmain third gameend\n",
    )
}

fn go_rig_of(plan: &str) -> (Rig, EntityId, EntityId) {
    let mut rig = goal_rig(plan);
    let trigger = EntityId::new(30, 0);
    rig.module.entities.push(EntityDescriptor {
        id: trigger,
        kind: EntityKind::Trigger,
        tag: Some("syn_spawn".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    let p = Position::new;
    rig.module.polygons.push(cotoroid_protocol::PolygonView {
        entity: trigger,
        points: vec![
            p(20_000, 0, 0),
            p(22_000, 0, 0),
            p(22_000, 2_000, 0),
            p(20_000, 2_000, 0),
        ],
    });
    let npc = EntityId::new(20, 0);
    tagged_creature(&mut rig, npc, "syn_npc");
    (rig, trigger, npc)
}

/// (route-v71) A leader put down beside the trigger, not in it, still walks in.
#[test]
fn a_go_hint_is_not_done_beside_its_trigger() {
    let (mut rig, trigger, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    rig.snapshot.entities[0].position = Position::new(19_800, 1_000, 0);
    let dec = rig.step(10, &[], &q);
    assert_eq!(
        dec.goal.as_ref().and_then(|g| g.entity_id),
        Some(trigger),
        "{dec:?}"
    );
    assert_eq!(dec.commands.len(), 1, "{dec:?}");
    // The walk ended beside it: it is given up, not walked to for ever.
    let dec = rig.step(20, &[], &q);
    assert!(goal_order(&dec, npc), "{dec:?}");
}

/// (route-v101) The same trigger named by a later milestone is walked into again.
#[test]
fn a_go_hint_of_a_later_milestone_walks_into_the_same_trigger_again() {
    let (donor, trigger, _) = go_rig();
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @go:Syn_Spawn\nmain third journal:syn_q>=20 @go:Syn_Spawn\nmain last gameend\n",
    );
    rig.module = donor.module;
    let q = results(rig.player, Vec::new());
    let goes = |d: &Decision| d.goal.as_ref().and_then(|g| g.entity_id) == Some(trigger);
    let first = rig.step(10, &[], &q);
    assert!(goes(&first), "{first:?}");
    rig.snapshot.entities[0].position = Position::new(21_000, 1_000, 0);
    // There: the next decision finds nothing left to walk to.
    rig.step(400, &[], &q);
    let there = rig.step(410, &[], &q);
    assert!(!goes(&there), "{there:?}");
    rig.snapshot.entities[0].position = Position::new(0, 0, 0);
    let learnt = [CoreEvent::JournalUpdated {
        tick: Tick(499),
        quest: "syn_q".to_string(),
        state: 10,
        previous: None,
        source: cotoroid_protocol::JournalSource::Dialogue,
    }];
    let again = rig.step(500, &learnt, &q);
    assert!(goes(&again), "{again:?}");
}

#[test]
fn a_go_hint_walks_the_leader_into_its_trigger_before_the_talk_hint() {
    let (mut rig, trigger, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let first = rig.step(10, &[], &q);
    assert!(
        first.reasons.iter().any(|r| r.code == "goal_go"),
        "{first:?}"
    );
    assert_eq!(first.goal.as_ref().and_then(|g| g.entity_id), Some(trigger));
    assert_eq!(
        first.commands,
        vec![CoreCommand::MoveIntent {
            entity: rig.player,
            target: Position::new(21_000, 1_000, 0),
        }]
    );
    // Walking: no new order.
    rig.snapshot.entities[0].target = Some(Position::new(21_000, 1_000, 0));
    let walking = rig.step(11, &[], &q);
    assert!(walking.commands.is_empty(), "{walking:?}");
    assert!(walking.reasons.iter().any(|r| r.code == "goal_go"));
    // There: the talk hint is next, and the trigger is not walked to again.
    rig.snapshot.entities[0].position = Position::new(21_000, 1_000, 0);
    rig.snapshot.entities[0].target = None;
    let talk = rig.step(20, &[], &q);
    assert!(goal_order(&talk, npc), "{talk:?}");
    rig.snapshot.entities[0].position = Position::new(0, 0, 0);
    let later = rig.step(30, &[], &q);
    assert!(
        later.reasons.iter().all(|r| r.code != "goal_go"),
        "{later:?}"
    );
}

/// (route-v123) Walks that start and end on one spot give way to what else
/// there is to do long before the walk time is over (a console behind a door
/// that has locked).
#[test]
fn a_go_hint_gives_way_after_walks_that_get_nowhere() {
    let walks = |moves: bool| {
        let (mut rig, _, npc) = go_rig();
        let q = results(
            rig.player,
            vec![creature_affordance(npc, 1000, false, true)],
        );
        (0..8)
            .take_while(|n| {
                let t = 10 + n * 181;
                if moves {
                    rig.snapshot.entities[0].position = Position::new(1_500 * (*n as i64), 0, 0);
                }
                rig.snapshot.entities[0].target = None;
                let order = rig.step(t, &[], &q);
                rig.snapshot.entities[0].target = Some(Position::new(21_000, 1_000, 0));
                rig.step(t + 1, &[], &q);
                order.reasons.iter().any(|r| r.code == "goal_go")
            })
            .count()
    };
    assert_eq!(walks(false), 4);
    assert_eq!(walks(true), 8);
}

#[test]
fn a_go_hint_gives_up_after_its_walk_time() {
    let (mut rig, _, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let first = rig.step(10, &[], &q);
    assert!(first.reasons.iter().any(|r| r.code == "goal_go"));
    rig.snapshot.entities[0].target = Some(Position::new(21_000, 1_000, 0));
    let late = rig.step(10 + 3_000, &[], &q);
    assert!(late.reasons.iter().all(|r| r.code != "goal_go"), "{late:?}");
}

/// (route-v117) A hint may name the module its trigger leads to, and which of
/// several: the exits of an academy all shared one tag.
#[test]
fn a_go_hint_names_the_module_and_the_trigger() {
    use cotoroid_playtest::goals::GoalPlan;
    let plan = GoalPlan::parse("main a module:x @go:Syn_M02/2 @go:syn_m03\n").unwrap();
    assert_eq!(
        plan.milestones()[0].hints,
        vec![
            cotoroid_playtest::goals::GoalHint::Go("syn_m02/2".to_string()),
            cotoroid_playtest::goals::GoalHint::Go("syn_m03".to_string()),
        ]
    );
}

/// (route-v116) A long fight on the way to the trigger is not walking time: the
/// walk goes on after it.
#[test]
fn a_go_hint_goes_on_after_a_long_fight() {
    let (mut rig, _, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
    assert!(goes(&rig.step(10, &[], &q)));
    rig.snapshot.entities[0].in_combat = true;
    for t in 11..3_100 {
        rig.step(t, &[], &q);
    }
    rig.snapshot.entities[0].in_combat = false;
    let after = rig.step(3_100, &[], &q);
    assert!(goes(&after), "{after:?}");
    assert_eq!(after.commands.len(), 1, "{after:?}");
}

/// (route-v141) What another rule does between two decisions of a walk into a
/// trigger is no walking time.
#[test]
fn an_errand_on_the_way_is_no_walking_time() {
    let (mut rig, _, npc) = go_rig();
    let npc_near = || creature_affordance(npc, 1000, false, true);
    let walk = results(rig.player, vec![npc_near()]);
    let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
    assert!(goes(&rig.step(10, &[], &walk)));
    rig.snapshot.entities[0].target = Some(Position::new(21_000, 1_000, 0));
    assert!(goes(&rig.step(11, &[], &walk)));
    // A level waits: another rule has the next 2,000 ticks, its choices never
    // come.
    let errand = with_a_level_waiting(results(rig.player, vec![npc_near()]));
    let other = (12..2_012)
        .filter(|t| !goes(&rig.step(*t, &[], &errand)))
        .count() as u64;
    assert!(other > 0, "the errand takes some decisions");
    assert!(goes(&rig.step(3_005 + other / 2, &[], &walk)));
    assert!(!goes(&rig.step(3_020 + other, &[], &walk)), "its own time");
}

/// (route-v140) Foes that come into view round a corner do not end the walk
/// into a trigger; foes that hit the party do.
#[test]
fn a_go_walk_goes_on_past_foes_that_leave_the_party_alone() {
    for fighting in [false, true] {
        let (mut rig, _, npc) = go_rig();
        let foe = EntityId::new(41, 0);
        rig.add(foe, EntityKind::Creature, None);
        let calm = results(
            rig.player,
            vec![creature_affordance(npc, 1000, false, true)],
        );
        let met = results(
            rig.player,
            vec![
                creature_affordance(npc, 1000, false, true),
                creature_affordance(foe, 9_000, true, false),
            ],
        );
        let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
        assert!(!goes(&rig.step(9, &[], &met)), "no walk is begun");
        assert!(goes(&rig.step(10, &[], &calm)));
        rig.snapshot.entities[0].target = Some(Position::new(21_000, 1_000, 0));
        rig.snapshot.entities[0].position = Position::new(1_000, 0, 0);
        let n = rig.snapshot.entities.len();
        rig.snapshot.entities[n - 1].in_combat = fighting;
        assert!(goes(&rig.step(60, &[], &met)));
        rig.snapshot.entities[0].in_combat = true;
        assert!(!goes(&rig.step(61, &[], &met)), "the leader fights");
    }
}

/// (route-v73) A force field in the way: the leader stands still although it
/// is ordered on, so the walk is given up long before its time.
#[test]
fn a_go_hint_gives_up_when_the_leader_cannot_move_on() {
    let (mut rig, _, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
    let walked = (10..200).filter(|t| goes(&rig.step(*t, &[], &q))).count();
    assert_eq!(walked, 60, "the first order and 59 decisions standing");
}

/// (route-v142) The same when each decision is made twice: the first round of a
/// tick asks queries, and is no errand of another rule.
#[test]
fn a_decision_made_again_after_its_queries_is_no_errand() {
    let (mut rig, _, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
    let walked = (10..200)
        .filter(|t| {
            assert!(!goes(&rig.step(*t, &[], &[])), "a round of queries");
            goes(&rig.step(*t, &[], &q))
        })
        .count();
    assert_eq!(walked, 60, "the first order and 59 decisions standing");
}

/// (route-v71) A trigger the leader never reached is walked to again when
/// another door has opened, and only then.
#[test]
fn a_go_hint_out_of_reach_is_tried_again_when_a_door_opens() {
    let (mut rig, _, npc) = go_rig();
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
    assert!(goes(&rig.step(10, &[], &q)));
    assert!(!goes(&rig.step(3_010, &[], &q)), "given up");
    assert!(!goes(&rig.step(3_020, &[], &q)), "nothing has changed");
    rig.add(EntityId::new(40, 0), EntityKind::Door, Some(true));
    let again = rig.step(3_030, &[], &q);
    assert!(goes(&again), "{again:?}");
}

/// (route-v189) A door broken down opens the way as well: it goes from the
/// world without ever reading as open.
#[test]
fn a_go_hint_out_of_reach_is_tried_again_when_a_door_is_broken_down() {
    let (mut rig, _, npc) = go_rig();
    let door = EntityId::new(40, 0);
    let mut descriptor = rig.module.entities[0].clone();
    descriptor.id = door;
    descriptor.kind = EntityKind::Door;
    descriptor.tag = Some("syn_field".to_string());
    rig.module.entities.push(descriptor);
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let goes = |d: &Decision| d.reasons.iter().any(|r| r.code == "goal_go");
    assert!(goes(&rig.step(10, &[], &q)));
    let given_up = (3_010..3_020).any(|t| !goes(&rig.step(t, &[], &q)));
    assert!(given_up);
    assert!(!goes(&rig.step(3_020, &[], &q)), "the door still stands");
    rig.snapshot.entities.retain(|e| e.id != door);
    let again = rig.step(3_030, &[], &q);
    assert!(goes(&again), "{again:?}");
}

/// (route-v118) A trigger out of reach: the closed door nearest to it is
/// opened, not the one nearest to the leader.
#[test]
fn a_go_hint_out_of_reach_opens_the_door_nearest_to_its_trigger() {
    let (mut rig, _, npc) = go_rig();
    let (near, far) = (EntityId::new(40, 0), EntityId::new(41, 0));
    let mut doors = vec![creature_affordance(npc, 1000, false, true)];
    for (id, x) in [(near, 2_000), (far, 17_000)] {
        rig.add(id, EntityKind::Door, Some(false));
        rig.snapshot.entities.last_mut().unwrap().position = Position::new(x, 1_000, 0);
        let mut a = creature_affordance(id, x.unsigned_abs(), false, true);
        a.kind = EntityKind::Door;
        a.open = Some(false);
        a.action = Some(DefaultAction::Open);
        doors.push(a);
    }
    let q = results(rig.player, doors);
    let opened = (10..400).find_map(|t| {
        let d = rig.step(t, &[], &q);
        d.reasons
            .iter()
            .any(|r| r.code == "goal_go_door")
            .then(|| d.commands.clone())
    });
    assert_eq!(
        opened,
        Some(vec![CoreCommand::Interact {
            actor: rig.player,
            target: far,
            queue: QueueMode::Replace,
        }])
    );
}

/// (route-v186) The walk to a door picked for a hint is stopped when its path
/// crosses an exit that leads no nearer; any other walk goes on.
#[test]
fn a_walk_to_a_door_across_the_way_back_is_stopped() {
    let stopped = |corner_y: i64| {
        let (mut rig, _, npc) = go_rig();
        let here = rig.graph.node(NodeKind::Module, "module:end_m01aa");
        let back = rig.graph.node(NodeKind::Module, "module:m_back");
        let tr = rig
            .graph
            .node(NodeKind::Transition, "transition:end_m01aa/trigger#3");
        rig.graph.edge(here, EdgeKind::Contains, tr, "");
        rig.graph.edge(tr, EdgeKind::Leads, back, "");
        let (exit, door) = (EntityId::new(31, 0), EntityId::new(41, 0));
        rig.module.entities.push(EntityDescriptor {
            id: exit,
            kind: EntityKind::Trigger,
            tag: Some("syn_back".to_string()),
            template: None,
            model: None,
            head: None,
            git_index: Some(3),
            sound_audio: None,
        });
        let p = Position::new;
        rig.module.polygons.push(cotoroid_protocol::PolygonView {
            entity: exit,
            points: vec![
                p(8_000, 5_000, 0),
                p(10_000, 5_000, 0),
                p(10_000, 7_000, 0),
                p(8_000, 7_000, 0),
            ],
        });
        rig.add(door, EntityKind::Door, Some(false));
        rig.snapshot.entities.last_mut().unwrap().position = p(17_000, 1_000, 0);
        let mut a = creature_affordance(door, 17_000, false, true);
        a.kind = EntityKind::Door;
        a.open = Some(false);
        a.action = Some(DefaultAction::Open);
        let q = results(
            rig.player,
            vec![creature_affordance(npc, 1000, false, true), a],
        );
        let code = |d: &Decision, c: &str| d.reasons.iter().any(|r| r.code == c);
        let at = (10..400)
            .find(|t| code(&rig.step(*t, &[], &q), "goal_go_door"))
            .expect("the door is picked");
        let mut walking = q.clone();
        walking[0] = status_doing(
            rig.player,
            None,
            Some(CurrentActionView {
                action_id: ActionId(5),
                kind: ActionKind::Interact,
                phase: ActionPhase::Approaching,
                target: Some(ActionTargetView::Entity(door)),
            }),
        );
        let planned = CoreEvent::PathPlanned {
            tick: Tick(at + 1),
            entity: rig.player,
            corners: vec![p(9_000, corner_y, 0), p(17_000, 1_000, 0)],
        };
        let dec = rig.step(at + 1, &[planned], &walking);
        let stop = code(&dec, "door_walk_leaves");
        assert_eq!(
            stop,
            matches!(dec.commands[..], [CoreCommand::MoveIntent { .. }]),
            "{dec:?}"
        );
        stop
    };
    assert!(stopped(6_000), "the path bends through the way back");
    assert!(!stopped(1_000), "the path stays clear of it");
}

#[test]
fn a_reply_the_plan_names_is_taken_before_the_journal_lead() {
    // Reply 5 leads to the milestone's journal; the plan names reply 0.
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_host @reply:test_menu:0:0\nmain third gameend\n",
    );
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(0), "{dec:?}");
}

/// (route-v96) Several replies of one entry are taken in the plan's order,
/// each once a conversation: a menu is not left by its "log out" first.
#[test]
fn replies_of_one_entry_are_taken_in_the_plan_order() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_host @reply:test_menu:0:5 @reply:test_menu:0:0\nmain third gameend\n",
    );
    let first = chosen_offer(&rig.step(10, &[], &menu_identity()));
    assert_eq!(first, Some(1), "reply 5 comes first in the plan");
    // Back at the entry, in the same conversation.
    if let Some(d) = rig.snapshot.dialogue.as_mut() {
        d.node = cotoroid_protocol::DialogueNodeId(d.node.0 + 1);
    }
    let second = chosen_offer(&rig.step(80, &[], &menu_identity()));
    assert_eq!(second, Some(0), "then reply 0");
}

#[test]
fn a_reply_named_for_another_entry_changes_nothing() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_host @reply:test_menu:3:0\nmain third gameend\n",
    );
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}

#[test]
fn a_go_hint_after_a_talk_hint_waits_for_the_talk() {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_npc @go:syn_spawn\nmain third gameend\n",
    );
    let trigger = EntityId::new(30, 0);
    rig.module.entities.push(EntityDescriptor {
        id: trigger,
        kind: EntityKind::Trigger,
        tag: Some("syn_spawn".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    let p = Position::new;
    rig.module.polygons.push(cotoroid_protocol::PolygonView {
        entity: trigger,
        points: vec![
            p(20_000, 0, 0),
            p(22_000, 0, 0),
            p(22_000, 2_000, 0),
            p(20_000, 2_000, 0),
        ],
    });
    let npc = EntityId::new(20, 0);
    tagged_creature(&mut rig, npc, "syn_npc");
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    let first = rig.step(10, &[], &q);
    assert!(goal_order(&first, npc), "{first:?}");
}

/// (route-v71) The player was put down inside the trigger while a companion
/// led: it takes the lead, steps out, and walks in.
#[test]
fn a_player_already_inside_the_trigger_steps_out_and_walks_in() {
    let (mut rig, _, npc) = go_rig();
    let member = EntityId::new(2, 0);
    rig.add(member, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![member, rig.player];
    rig.snapshot.control.leader = Some(member);
    let inside = Position::new(21_000, 1_000, 0);
    rig.snapshot.entities[0].position = inside;
    let mut q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    q.push(status(member, None));
    let dec = rig.step(10, &[], &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::SetLeader { actor: rig.player }],
        "{dec:?}"
    );
    rig.snapshot.control.leader = Some(rig.player);
    let walks_to = |dec: &Decision| match dec.commands.first() {
        Some(CoreCommand::MoveIntent { target, .. }) => Some(*target),
        _ => None,
    };
    let dec = rig.step(11, &[], &q);
    let out = walks_to(&dec).expect("a walk out");
    assert!(
        out.x_mm < 20_000 || out.x_mm > 22_000 || out.y_mm < 0 || out.y_mm > 2_000,
        "{dec:?}"
    );
    rig.snapshot.entities[0].position = out;
    let dec = rig.step(40, &[], &q);
    assert_eq!(walks_to(&dec), Some(inside), "{dec:?}");
}

#[test]
fn a_go_hint_gives_the_lead_back_to_the_player_first() {
    // A trigger's script tests `GetIsPC`, true of the player only (ADR-0027).
    let (mut rig, _, npc) = go_rig();
    let member = EntityId::new(2, 0);
    rig.add(member, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![member, rig.player];
    rig.snapshot.control.leader = Some(member);
    let mut q = results(
        rig.player,
        vec![creature_affordance(npc, 1000, false, true)],
    );
    q.push(status(member, None));
    let dec = rig.step(10, &[], &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::SetLeader { actor: rig.player }],
        "{dec:?}"
    );
    assert!(dec.reasons.iter().any(|r| r.code == "goal_go_lead"));
}

// ---- route-v25: Easy as the plan's last resort ---------------------------------

#[test]
fn a_milestone_that_needs_easy_sets_easy_and_the_next_puts_normal_back() {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second module:syn_other @needs:easy\nmain third module:syn_last\n",
    );
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::SetDifficulty {
            difficulty: cotoroid_protocol::Difficulty::Easy
        }],
        "{dec:?}"
    );
    assert!(dec.reasons.iter().any(|r| r.code == "goal_difficulty"));
    rig.snapshot.difficulty = cotoroid_protocol::Difficulty::Easy;
    let held = rig.step(11, &[], &q);
    assert!(
        held.reasons.iter().all(|r| r.code != "goal_difficulty"),
        "{held:?}"
    );
    // The milestone is reached: Normal again.
    rig.module.module = "syn_other".to_string();
    let back = rig.step(20, &[], &q);
    assert_eq!(
        back.commands,
        vec![CoreCommand::SetDifficulty {
            difficulty: cotoroid_protocol::Difficulty::Normal
        }],
        "{back:?}"
    );
}

#[test]
fn a_plan_without_easy_never_touches_the_difficulty() {
    let mut rig = goal_rig("main first module:end_m01aa\nmain second module:syn_other\n");
    let dec = rig.step(10, &[], &results(rig.player, Vec::new()));
    assert!(
        dec.reasons.iter().all(|r| r.code != "goal_difficulty"),
        "{dec:?}"
    );
}

// ---- route-v26: every party member is dressed; grenades at first contact --------------

fn armour_item(id: u32) -> ItemView {
    ItemView {
        item: ItemId(id),
        base_item: 38,
        stack: 1,
        tag: "plate".to_string(),
        equip_slots: 1 << 1,
        usable: false,
        text: cotoroid_protocol::ItemText::default(),
    }
}

fn worn_clothes(tag: &str) -> EquippedView {
    EquippedView {
        slot: 1,
        item: ItemView {
            tag: tag.to_string(),
            ..armour_item(90)
        },
    }
}

fn armour_options(id: u32, legal: bool, comparison: i32) -> QueryResult {
    QueryResult::ItemOptions(Some(ItemOptionsView {
        item: ItemId(id),
        activation_power: None,
        raw_talent_category: None,
        use_category: ItemUseCategory::Unknown,
        legal_target_kinds: LegalTargetKinds {
            self_target: false,
            creature: false,
            placeable: false,
            door: false,
            item: false,
        },
        charges: None,
        stack_size: 1,
        equipment: vec![EquipmentSlotOption {
            slot: 1,
            legal,
            comparison: Some(comparison),
        }],
    }))
}

/// A leader and one companion, both in clothes, with an armour in the pack.
fn party_gear_rig() -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let mate = EntityId::new(3, 0);
    rig.add(mate, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![rig.player, mate];
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![armour_item(50)]),
        QueryResult::Equipment(vec![worn_clothes("clothes")]),
        QueryResult::Journal(Vec::new()),
        status(mate, None),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(vec![worn_clothes("clothes")]),
    ];
    (rig, mate, q)
}

/// One whole tick: the first query round (which decides what is read), then
/// its answers.
fn gear_step(rig: &mut Rig, tick: u64, q: &[QueryResult]) -> Decision {
    let _ = rig.step(tick, &[], &[]);
    rig.step(tick, &[], q)
}

fn equip_actor(dec: &Decision) -> Option<(EntityId, ItemId, u8)> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::Equip { actor, item, slot } => Some((*actor, *item, *slot)),
        _ => None,
    })
}

#[test]
fn a_companion_in_clothes_puts_on_armour_from_the_pack() {
    let (mut rig, mate, q) = party_gear_rig();
    // The leader's options are asked for first; it gains nothing from it.
    let ask = gear_step(&mut rig, 10, &q);
    assert_eq!(ask.reasons[0].code, "query_armor_options", "{ask:?}");
    assert!(matches!(
        ask.queries[0],
        Query::ItemOptions { actor, .. } if actor == rig.player
    ));
    rig.step(11, &[], &[armour_options(50, true, -1)]);
    // Then the companion's.
    let ask = gear_step(&mut rig, 12, &q);
    assert!(
        matches!(ask.queries[0], Query::ItemOptions { actor, .. } if actor == mate),
        "{ask:?}"
    );
    rig.step(13, &[], &[armour_options(50, true, 3)]);
    let dec = gear_step(&mut rig, 14, &q);
    assert_eq!(
        equip_actor(&dec),
        Some((mate, ItemId(50), 1)),
        "{:?}",
        dec.reasons
    );
    assert_eq!(dec.reasons[0].code, "equip_better_armor");
}

#[test]
fn armour_illegal_for_the_leader_goes_to_a_companion_who_may_wear_it() {
    let (mut rig, mate, q) = party_gear_rig();
    gear_step(&mut rig, 10, &q);
    rig.step(11, &[], &[armour_options(50, false, 5)]);
    gear_step(&mut rig, 12, &q);
    rig.step(13, &[], &[armour_options(50, true, 2)]);
    let dec = gear_step(&mut rig, 14, &q);
    assert_eq!(equip_actor(&dec), Some((mate, ItemId(50), 1)), "{dec:?}");
}

#[test]
fn a_companion_without_a_weapon_wields_one_from_the_pack() {
    let (mut rig, mate, mut q) = party_gear_rig();
    q[2] = QueryResult::Inventory(vec![weapon_item(PISTOL)]);
    // The leader holds a weapon, the companion does not.
    q[3] = QueryResult::Equipment(vec![
        worn_clothes("clothes"),
        EquippedView {
            slot: 4,
            item: pack_item(41, &[4, 5]),
        },
    ]);
    let dec = gear_step(&mut rig, 10, &q);
    assert_eq!(equip_actor(&dec), Some((mate, PISTOL, 4)), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "equip_weapon");
}

#[test]
fn a_grenade_is_thrown_at_a_pack_that_charges_from_six_metres() {
    let (mut rig, q) = grenade_rig(&[(8, 6000, 0), (9, 6500, 1000), (10, 7000, -800)], true);
    let dec = rig.step(10, &[], &q);
    assert!(thrown_at(&dec).is_some(), "{dec:?}");
}

#[test]
fn the_followers_gear_is_read_again_only_after_the_party_items_change() {
    let (mut rig, mate, q) = party_gear_rig();
    let reads_mate = |dec: &Decision| {
        dec.queries
            .iter()
            .any(|q| matches!(q, Query::Equipment { owner } if *owner == mate))
    };
    // The first tick reads everyone's gear.
    assert!(reads_mate(&rig.step(10, &[], &[])));
    // The leader's options make the armour no gain for it, the companion's too.
    let _ = rig.step(10, &[], &q);
    let _ = rig.step(10, &[], &[armour_options(50, true, -1)]);
    let _ = gear_step(&mut rig, 11, &q);
    let _ = rig.step(11, &[], &[armour_options(50, true, -1)]);
    let _ = gear_step(&mut rig, 12, &q);
    // Nothing left to do: the companion's gear is no longer read.
    assert!(
        !reads_mate(&rig.step(13, &[], &[])),
        "read with nothing changed"
    );
    // The party's items change: it is read again.
    let changed = CoreEvent::ItemsChanged {
        tick: Tick(14),
        holders: vec![rig.player],
    };
    assert!(reads_mate(&rig.step(14, &[changed], &[])));
}

// ---- @put (route-v28) ---------------------------------------------------------

const PILE: EntityId = EntityId::new(30, 0);

fn put_rig() -> Rig {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @put:syn_pile:syn_bait,syn_bomb\nmain third gameend\n",
    );
    rig.module.entities.push(EntityDescriptor {
        id: PILE,
        kind: EntityKind::Placeable,
        tag: Some("Syn_Pile".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(PILE, EntityKind::Placeable, None);
    rig
}

fn pile_affordance(open: bool) -> Affordance {
    Affordance {
        target: PILE,
        kind: EntityKind::Placeable,
        action: Some(if open {
            DefaultAction::Close
        } else {
            DefaultAction::OpenContainer
        }),
        distance_mm: if open { 1000 } else { 4000 },
        in_range: open,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(open),
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    }
}

fn tagged_item(id: u32, tag: &str) -> ItemView {
    ItemView {
        tag: tag.to_string(),
        ..pack_item(id, &[])
    }
}

fn put_results(player: EntityId, open: bool, pack: Vec<ItemView>) -> Vec<QueryResult> {
    vec![
        status(player, None),
        QueryResult::Affordances(vec![pile_affordance(open)]),
        QueryResult::Inventory(pack),
        QueryResult::Journal(Vec::new()),
    ]
}

fn put_of(dec: &Decision) -> Option<ItemId> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::PutItem {
            container, item, ..
        } if *container == PILE => Some(*item),
        _ => None,
    })
}

/// (route-v28) With the first item of a `@put` in the pack, the bot opens the
/// container, puts each listed item in, in order, and does not loot it back.
#[test]
fn a_put_hint_opens_the_container_and_lays_the_items_in_it() {
    let mut rig = put_rig();
    let pack = vec![tagged_item(5, "syn_bomb"), tagged_item(6, "syn_bait")];
    let dec = rig.step(10, &[], &put_results(rig.player, false, pack.clone()));
    assert!(
        goal_order(&dec, PILE),
        "{:?} {:?}",
        dec.commands,
        dec.reasons
    );
    let dec = rig.step(20, &[], &put_results(rig.player, true, pack.clone()));
    assert_eq!(put_of(&dec), Some(ItemId(6)), "the bait first: {dec:?}");
    let dec = rig.step(21, &[], &put_results(rig.player, true, pack.clone()));
    assert_eq!(put_of(&dec), Some(ItemId(5)), "then the bomb: {dec:?}");
    let dec = rig.step(22, &[], &put_results(rig.player, true, pack));
    assert_eq!(put_of(&dec), None);
    assert!(
        !dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::TakeAll { container, .. } if *container == PILE)),
        "{:?}",
        dec.commands
    );
}

/// (route-v28) Without the first item, the container is left to the other
/// rules.
#[test]
fn a_put_hint_waits_for_its_first_item() {
    let mut rig = put_rig();
    let pack = vec![tagged_item(5, "syn_bomb")];
    let dec = rig.step(10, &[], &put_results(rig.player, false, pack));
    assert!(
        dec.reasons
            .iter()
            .all(|r| r.code != "goal_put"
                && !(r.code == "goal_hint" && r.explanation.contains("put"))),
        "{:?}",
        dec.reasons
    );
}

/// (route-v28) A creature the plan spares is never attacked while its
/// milestone is worked on, hostile and in sight though it is.
#[test]
fn a_spared_creature_is_not_attacked() {
    let beast = EntityId::new(40, 0);
    let mut spared = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @spare:syn_beast\nmain third gameend\n",
    );
    tagged_creature(&mut spared, beast, "Syn_Beast");
    let q = results(
        spared.player,
        vec![creature_affordance(beast, 3000, true, true)],
    );
    let dec = spared.step(10, &[], &q);
    assert!(!has_attack(&dec), "{:?} {:?}", dec.commands, dec.reasons);

    // (route-v101) One a script makes is spared as well.
    let mut made = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @spare:syn_beast\nmain third gameend\n",
    );
    tagged_creature(&mut made, beast, "Syn_Beast");
    let descriptor = made.module.entities.pop().expect("the beast");
    let created = CoreEvent::ObjectCreated {
        tick: Tick(10),
        descriptor,
        creator: None,
    };
    let dec = made.step(10, &[created], &q);
    assert!(!has_attack(&dec), "{:?} {:?}", dec.commands, dec.reasons);

    let mut plain = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10\nmain third gameend\n",
    );
    tagged_creature(&mut plain, beast, "Syn_Beast");
    let q = results(
        plain.player,
        vec![creature_affordance(beast, 3000, true, true)],
    );
    let dec = plain.step(10, &[], &q);
    assert!(has_attack(&dec), "{:?} {:?}", dec.commands, dec.reasons);
}

/// (route-v28) The leader's combat flag outlasts a fight: with no hostile
/// engaged, the plan's hints act though it is still set.
#[test]
fn a_hint_acts_while_the_leaders_combat_flag_outlasts_the_fight() {
    let mut rig = put_rig();
    rig.snapshot.entities[0].in_combat = true;
    let pack = vec![tagged_item(5, "syn_bomb"), tagged_item(6, "syn_bait")];
    let dec = rig.step(10, &[], &put_results(rig.player, false, pack));
    assert!(
        goal_order(&dec, PILE),
        "{:?} {:?}",
        dec.commands,
        dec.reasons
    );
}

/// (route-v28) After a put the leader stands still while the container's
/// scene starts: a new order would clear the conversation a script queues
/// on the player.
#[test]
fn the_leader_stands_still_after_a_put() {
    let mut rig = put_rig();
    let pack = vec![tagged_item(6, "syn_bait")];
    let dec = rig.step(20, &[], &put_results(rig.player, true, pack.clone()));
    assert_eq!(put_of(&dec), Some(ItemId(6)), "{dec:?}");
    let dec = rig.step(30, &[], &put_results(rig.player, true, pack));
    assert!(dec.commands.is_empty(), "{:?}", dec.commands);
    assert!(
        dec.reasons.iter().any(|r| r.code == "goal_put_settle"),
        "{:?}",
        dec.reasons
    );
}

const LIFT: EntityId = EntityId::new(31, 0);

fn lift_rig() -> Rig {
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @use:syn_lift\nmain third gameend\n",
    );
    rig.module.entities.push(EntityDescriptor {
        id: LIFT,
        kind: EntityKind::Door,
        tag: Some("syn_lift".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(LIFT, EntityKind::Door, None);
    rig
}

fn lift_results(player: EntityId) -> Vec<QueryResult> {
    vec![
        status(player, None),
        QueryResult::Affordances(vec![Affordance {
            target: LIFT,
            kind: EntityKind::Door,
            action: Some(DefaultAction::Open),
            distance_mm: 4000,
            in_range: false,
            line_of_sight: Some(true),
            hostile: None,
            open: Some(false),
            locked: None,
            unavailable: None,
            extra: Vec::new(),
        }]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ]
}

/// (route-v29) A `@use` hint whose object took the party to another module
/// is done: the lift on the far side carries the same tag and is not used
/// to ride back.
#[test]
fn a_use_hint_that_took_the_party_elsewhere_is_not_used_again() {
    let mut rig = lift_rig();
    let dec = rig.step(10, &[], &lift_results(rig.player));
    assert!(goal_order(&dec, LIFT), "{:?}", dec.reasons);
    let ride = vec![CoreEvent::InteractionCompleted {
        tick: Tick(20),
        action: ActionId(20),
        actor: rig.player,
        target: LIFT,
        act: DefaultAction::Open,
        effect: InteractEffect::TransitionRequested,
        approach_ticks: 0,
        hooks: Vec::new(),
    }];
    // The ride lands in the next module, where the lift back carries the same
    // tag.
    rig.module.module = "end_m01ab".to_string();
    // One try of two is spent: without the ride the lift would be ordered
    // again now.
    let dec = rig.step(20, &ride, &lift_results(rig.player));
    assert!(!goal_order(&dec, LIFT), "used again: {:?}", dec.reasons);
}

/// (route-v29) A companion leading that fails three interactions in a row as
/// unreachable (it stands in an elevator shaft it was placed in) hands the
/// lead back to the main character.
#[test]
fn a_companion_leader_that_reaches_nothing_hands_the_lead_back() {
    let mut rig = Rig::new();
    let mate = EntityId::new(7, 0);
    rig.add(mate, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![rig.player, mate];
    rig.snapshot.control.leader = Some(mate);
    let fail = |tick: u64| CoreEvent::InteractionFailed {
        tick: Tick(tick),
        action: ActionId(tick),
        actor: mate,
        target: EntityId::new(30, 0),
        reason: cotoroid_protocol::InteractionFailure::Unreachable,
    };
    for tick in [10, 20] {
        let dec = rig.step(tick, &[fail(tick)], &results(rig.player, Vec::new()));
        assert!(
            dec.reasons.iter().all(|r| r.code != "stuck_leader_back"),
            "too soon at {tick}"
        );
    }
    assert!(rig.policy.marked_unreachable(EntityId::new(30, 0)));
    let dec = rig.step(30, &[fail(30)], &results(rig.player, Vec::new()));
    assert!(
        dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::SetLeader { actor } if *actor == rig.player)),
        "{:?} {:?}",
        dec.commands,
        dec.reasons
    );
    // (route-v37) What the companion could not reach, the main character
    // tries again (a door into the next module was given up for good).
    assert!(!rig.policy.marked_unreachable(EntityId::new(30, 0)));
}

/// (route-v191) A companion that was stuck and has walked away from there may
/// lead again: it is the one that can open the next locked door.
#[test]
fn a_stuck_companion_that_walks_away_is_no_longer_stuck() {
    let mut rig = Rig::new();
    let mate = EntityId::new(7, 0);
    rig.add(mate, EntityKind::Creature, None);
    rig.snapshot.control.party = vec![rig.player, mate];
    rig.snapshot.control.leader = Some(mate);
    for tick in [10, 20, 30] {
        let fail = CoreEvent::InteractionFailed {
            tick: Tick(tick),
            action: ActionId(tick),
            actor: mate,
            target: EntityId::new(30, 0),
            reason: cotoroid_protocol::InteractionFailure::Unreachable,
        };
        rig.step(tick, &[fail], &results(rig.player, Vec::new()));
    }
    assert!(rig.policy.marked_stuck(mate));
    rig.snapshot.control.leader = Some(rig.player);
    rig.step(40, &[], &results(rig.player, Vec::new()));
    assert!(rig.policy.marked_stuck(mate), "it has not moved");
    let body = rig
        .snapshot
        .entities
        .iter_mut()
        .find(|e| e.id == mate)
        .expect("the companion stands there");
    body.position.x_mm += 5_000;
    rig.step(50, &[], &results(rig.player, Vec::new()));
    assert!(!rig.policy.marked_stuck(mate));
}

/// (route-v71) A hinted creature out of reach is tried again once another door
/// stands open (a terminal opened it), and only once per set of open doors.
#[test]
fn an_opened_door_gives_an_unreachable_hint_its_tries_back() {
    const DROID: EntityId = EntityId::new(32, 0);
    const DOOR: EntityId = EntityId::new(33, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_droid\nmain third gameend\n",
    );
    rig.module.entities.push(EntityDescriptor {
        id: DROID,
        kind: EntityKind::Creature,
        tag: Some("syn_droid".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(DROID, EntityKind::Creature, None);
    rig.add(DOOR, EntityKind::Door, Some(false));
    let results = |player: EntityId| {
        vec![
            status(player, None),
            QueryResult::Affordances(vec![Affordance {
                target: DROID,
                kind: EntityKind::Creature,
                action: Some(DefaultAction::Talk),
                distance_mm: 20_000,
                in_range: false,
                line_of_sight: Some(false),
                hostile: Some(false),
                open: None,
                locked: None,
                unavailable: None,
                extra: Vec::new(),
            }]),
            QueryResult::Inventory(Vec::new()),
            QueryResult::Journal(Vec::new()),
        ]
    };
    let fail = |player: EntityId, t: u64| {
        vec![CoreEvent::InteractionFailed {
            tick: Tick(t),
            action: ActionId(t),
            actor: player,
            target: DROID,
            reason: cotoroid_protocol::InteractionFailure::Unreachable,
        }]
    };
    let res = results(rig.player);
    let player = rig.player;
    let orders = |rig: &mut Rig, from: u64| {
        // An order fails on the next tick; nothing else happens.
        let mut ordered = false;
        (0..6u64)
            .filter(|i| {
                let t = from + 10 * i;
                let events = if ordered { fail(player, t) } else { Vec::new() };
                let dec = rig.step(t, &events, &res);
                ordered = goal_order(&dec, DROID);
                ordered
            })
            .count()
    };
    assert_eq!(orders(&mut rig, 10), 2, "two tries while nothing opens");
    let door = |rig: &mut Rig, open: bool| {
        rig.snapshot
            .entities
            .iter_mut()
            .find(|e| e.id == DOOR)
            .unwrap()
            .open = Some(open);
    };
    door(&mut rig, true);
    assert_eq!(orders(&mut rig, 100), 2, "an opened door gives them back");
    door(&mut rig, false);
    assert_eq!(
        orders(&mut rig, 200),
        0,
        "a set of doors seen before does not"
    );
}

/// (route-v30) A hinted creature the leader cannot reach stands behind a
/// closed door: the closed door nearest to it is opened, then the hint acts
/// again.
#[test]
fn an_unreachable_hint_target_gets_the_door_before_it_opened() {
    const DROID: EntityId = EntityId::new(32, 0);
    const DOOR: EntityId = EntityId::new(33, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_droid\nmain third gameend\n",
    );
    rig.module.entities.push(EntityDescriptor {
        id: DROID,
        kind: EntityKind::Creature,
        tag: Some("syn_droid".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(DROID, EntityKind::Creature, None);
    rig.snapshot.entities.last_mut().unwrap().position = Position::new(20_000, 0, 0);
    rig.add(DOOR, EntityKind::Door, Some(false));
    rig.snapshot.entities.last_mut().unwrap().position = Position::new(10_000, 0, 0);
    let results = |player: EntityId, door_open: bool| {
        vec![
            status(player, None),
            QueryResult::Affordances(vec![
                Affordance {
                    target: DROID,
                    kind: EntityKind::Creature,
                    action: Some(DefaultAction::Talk),
                    distance_mm: 20_000,
                    in_range: false,
                    line_of_sight: Some(false),
                    hostile: Some(false),
                    open: None,
                    locked: None,
                    unavailable: None,
                    extra: Vec::new(),
                },
                Affordance {
                    target: DOOR,
                    kind: EntityKind::Door,
                    action: Some(if door_open {
                        DefaultAction::Close
                    } else {
                        DefaultAction::Open
                    }),
                    distance_mm: 10_000,
                    in_range: false,
                    line_of_sight: Some(true),
                    hostile: None,
                    open: Some(door_open),
                    locked: None,
                    unavailable: None,
                    extra: Vec::new(),
                },
            ]),
            QueryResult::Inventory(Vec::new()),
            QueryResult::Journal(Vec::new()),
        ]
    };
    let dec = rig.step(10, &[], &results(rig.player, false));
    assert!(goal_order(&dec, DROID), "{:?}", dec.reasons);
    let fail = vec![CoreEvent::InteractionFailed {
        tick: Tick(20),
        action: ActionId(20),
        actor: rig.player,
        target: DROID,
        reason: cotoroid_protocol::InteractionFailure::Unreachable,
    }];
    let dec = rig.step(20, &fail, &results(rig.player, false));
    assert!(goal_order(&dec, DOOR), "{:?}", dec.reasons);
    assert!(dec.reasons.iter().any(|r| r.code == "goal_hint_door"));
    rig.snapshot
        .entities
        .iter_mut()
        .find(|e| e.id == DOOR)
        .unwrap()
        .open = Some(true);
    let opened = vec![CoreEvent::InteractionCompleted {
        tick: Tick(30),
        action: ActionId(21),
        actor: rig.player,
        target: DOOR,
        act: DefaultAction::Open,
        effect: InteractEffect::DoorOpened,
        approach_ticks: 0,
        hooks: Vec::new(),
    }];
    let dec = rig.step(30, &opened, &results(rig.player, true));
    assert!(goal_order(&dec, DROID), "{:?}", dec.reasons);
}

fn race_snapshot(player: EntityId, pad_x_mm: i64) -> WorldSnapshot {
    use cotoroid_protocol::{CraftView, FollowerView, MinigameKind, MinigameView, PlayContext};
    let mut snapshot = snapshot_of(player);
    snapshot.control.context = PlayContext::Minigame {
        kind: MinigameKind::Race,
    };
    let still = [0, 0, 0, 1 << 30];
    snapshot.minigame = Some(MinigameView {
        kind: MinigameKind::Race,
        clock_ticks: 10,
        craft: CraftView {
            position: Position::new(0, 0, 0),
            offset_micro: [0, 0, 0],
            speed_milli: 0,
            target_speed_milli: 0,
            raises: 0,
            hit_points: 10,
            max_hit_points: 10,
            invulnerable: false,
            rotation_q30: still,
        },
        followers: vec![FollowerView {
            index: 2,
            position: Position::new(pad_x_mm, 20_000, 0),
            rotation_q30: still,
            hit_points: 1,
        }],
        gone: Vec::new(),
        bullets: Vec::new(),
        speed_blur_milli: None,
        clip_mm: (100, 1_000_000),
    });
    snapshot
}

/// (route-v37) A race is played with the core's weave policy: the scene is
/// read once a session, then the throttle is held and the craft steered
/// toward the pad ahead; the input is sent on change only, and again once a
/// new session opens.
#[test]
fn a_race_is_played_by_steering_to_the_pad_ahead_with_the_throttle_held() {
    let mut rig = Rig::new();
    rig.snapshot = race_snapshot(rig.player, 5_000);
    let ask = rig.step(1, &[], &[]);
    assert!(
        matches!(ask.queries.as_slice(), [Query::MinigameScene]),
        "{:?}",
        ask.queries
    );
    let scene = [QueryResult::MinigameScene(None)];
    let first = rig.step(1, &[], &scene);
    let CoreCommand::MinigameInput { steer, fire, .. } = first.commands[0] else {
        panic!("expected a minigame input, got {:?}", first.commands);
    };
    assert!(fire, "the throttle is held");
    assert_ne!(steer, 0, "a pad 5 m across is steered to");
    let same = rig.step(2, &[], &[]);
    assert!(
        !same
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::MinigameInput { .. })),
        "an unchanged input is not sent again: {:?}",
        same.commands
    );
    // Back in the world, then a new race: the input is sent again.
    rig.snapshot = snapshot_of(rig.player);
    let _ = rig.step(3, &[], &[]);
    rig.snapshot = race_snapshot(rig.player, 5_000);
    let again = rig.step(4, &[], &scene);
    assert!(
        matches!(again.commands[0], CoreCommand::MinigameInput { .. }),
        "{:?}",
        again.commands
    );
}

/// (route-v37) At a party selection screen the companion a milestone's
/// `@needs:npcN` names is picked before the current members are kept: a door
/// opens only for T3-M4.
#[test]
fn the_companion_the_plan_needs_is_picked_at_the_party_screen() {
    use cotoroid_playtest::goals::GoalPlan;
    use cotoroid_protocol::{PartySelectionView, PartySlotView, PlayContext};
    let plan = GoalPlan::parse(
        "planet one\nmain a module:end_m01aa\nmain b module:end_m01ab @needs:npc7\n",
    )
    .expect("plan");
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new("end_m01ab").with_goals(plan);
    rig.snapshot.control.context = PlayContext::PartySelection;
    let slot = |npc: i32, chosen: bool| PartySlotView {
        npc,
        template: None,
        selectable: true,
        forced: false,
        chosen,
        entity: None,
        stance: cotoroid_protocol::PartyStance::Balanced,
    };
    let view = PartySelectionView {
        exit_script: String::new(),
        forced: Vec::new(),
        max_picks: 2,
        slots: vec![slot(0, true), slot(2, true), slot(7, false)],
    };
    // The plan's first milestone becomes the one worked on.
    let _ = rig.step(1, &[], &[]);
    let d = rig.step(2, &[], &[QueryResult::PartySelection(Some(view))]);
    let picked = d.commands.iter().find_map(|c| match c {
        CoreCommand::ChooseParty { members } => Some(members.clone()),
        _ => None,
    });
    assert_eq!(picked, Some(vec![7, 0]), "{:?}", d.reasons);
}

#[test]
fn a_dead_check_is_met_when_the_tagged_creature_dies_in_front_of_the_bot() {
    use cotoroid_playtest::goals::GoalPlan;
    let plan = GoalPlan::parse(
        "planet one\nmain a module:end_m01aa\nmain b dead:SYN_Boss111 @kill:SYN_Boss111\nmain c module:end_m01ac\n",
    )
    .expect("plan");
    let mut rig = Rig::new();
    rig.policy = RoutePolicy::new("end_m01ab").with_goals(plan);
    let boss = EntityId::new(2, 0);
    rig.add(boss, EntityKind::Creature, None);
    rig.module.entities.push(EntityDescriptor {
        id: boss,
        kind: EntityKind::Creature,
        tag: Some("SYN_Boss111".to_string()),
        template: Some("syn_boss111".to_string()),
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    let _ = rig.step(1, &[], &[]);
    assert_eq!(rig.policy.current_goal(), Some("b"));
    let _ = rig.step(2, &[died(2, boss)], &[]);
    let _ = rig.step(3, &[], &[]);
    assert_eq!(rig.policy.current_goal(), Some("c"));
}

/// (route-v38) A hinted conversation partner that is here but cannot be
/// talked to yet (a scene walks it over) is waited for, a while, instead of
/// talking to bystanders.
#[test]
fn a_hinted_partner_not_yet_to_be_talked_to_is_waited_for() {
    const BREJIK: EntityId = EntityId::new(32, 0);
    const BYSTANDER: EntityId = EntityId::new(33, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_brejik\nmain third gameend\n",
    );
    tagged_creature(&mut rig, BREJIK, "syn_brejik");
    tagged_creature(&mut rig, BYSTANDER, "syn_bystander");
    let talk = |target: EntityId, unavailable: bool| Affordance {
        target,
        kind: EntityKind::Creature,
        action: Some(DefaultAction::Talk),
        distance_mm: 3_000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: Some(false),
        open: None,
        locked: None,
        unavailable: unavailable.then_some(cotoroid_protocol::RejectReason::NotCommandable),
        extra: Vec::new(),
    };
    let q = |player| {
        let mut q = results(player, vec![talk(BREJIK, true), talk(BYSTANDER, false)]);
        q.push(QueryResult::Credits(0));
        q
    };
    let dec = rig.step(10, &[], &q(rig.player));
    assert!(
        dec.reasons.iter().any(|r| r.code == "goal_hint_wait"),
        "{:?}",
        dec.reasons
    );
    assert!(dec.commands.is_empty(), "{:?}", dec.commands);
    // Twenty seconds on, the wait is over.
    let dec = rig.step(10 + 1200, &[], &q(rig.player));
    assert!(
        dec.reasons.iter().all(|r| r.code != "goal_hint_wait"),
        "{:?}",
        dec.reasons
    );
}

/// (route-v38) A creature a script created is found by its tag: the module
/// view holds only what the area file placed (Brejik after the race).
#[test]
fn a_hinted_creature_a_script_created_is_talked_to() {
    const BREJIK: EntityId = EntityId::new(68, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_brejik\nmain third gameend\n",
    );
    rig.add(BREJIK, EntityKind::Creature, None);
    let created = CoreEvent::ObjectCreated {
        tick: Tick(10),
        descriptor: EntityDescriptor {
            id: BREJIK,
            kind: EntityKind::Creature,
            tag: Some("syn_brejik".to_string()),
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: None,
        },
        creator: None,
    };
    let q = results(
        rig.player,
        vec![Affordance {
            target: BREJIK,
            kind: EntityKind::Creature,
            action: Some(DefaultAction::Talk),
            distance_mm: 3_000,
            in_range: false,
            line_of_sight: Some(true),
            hostile: Some(false),
            open: None,
            locked: None,
            unavailable: None,
            extra: Vec::new(),
        }],
    );
    let dec = rig.step(10, &[created], &q);
    assert!(goal_order(&dec, BREJIK), "{:?}", dec.reasons);
}

/// (route-v38) A reply the core takes by itself that the plan names counts as
/// taken: the hint after it acts.
#[test]
fn an_automatic_reply_the_plan_names_lets_the_next_hint_act() {
    const NEXT: EntityId = EntityId::new(40, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @reply:syn_dlg:3:5 @talk:syn_next\nmain third gameend\n",
    );
    tagged_creature(&mut rig, NEXT, "syn_next");
    let q = |player| {
        results(
            player,
            vec![Affordance {
                target: NEXT,
                kind: EntityKind::Creature,
                action: Some(DefaultAction::Talk),
                distance_mm: 3_000,
                in_range: false,
                line_of_sight: Some(true),
                hostile: Some(false),
                open: None,
                locked: None,
                unavailable: None,
                extra: Vec::new(),
            }],
        )
    };
    let dec = rig.step(10, &[], &q(rig.player));
    assert!(!goal_order(&dec, NEXT), "the reply is not taken yet");
    let events = [
        CoreEvent::DialogueStarted {
            tick: Tick(11),
            conversation: ConversationId(4),
            dialogue: "syn_dlg".to_string(),
            owner: ScriptObject::Entity(NEXT),
            listener: Some(rig.player),
            kind: DialogueKind::Cinematic,
            source: cotoroid_protocol::DialogueStartSource::Action {
                caller: ScriptObject::Entity(NEXT),
            },
        },
        CoreEvent::DialogueNodeEntered {
            tick: Tick(11),
            conversation: ConversationId(4),
            node: DialogueNodeId(9),
            entry: 3,
            speaker: None,
            voice_resref: None,
            lip_resrefs: Vec::new(),
            listener: None,
            text: DialogueText::default(),
            tokens: Vec::new(),
            replies: Vec::new(),
            ticks: 60,
            timing: cotoroid_protocol::NodeTiming::Default,
        },
        CoreEvent::DialogueReplyChosen {
            tick: Tick(11),
            conversation: ConversationId(4),
            node: DialogueNodeId(9),
            index: 0,
            reply: 5,
            automatic: true,
        },
    ];
    let _ = rig.step(11, &events, &q(rig.player));
    let dec = rig.step(20, &[], &q(rig.player));
    assert!(goal_order(&dec, NEXT), "{:?}", dec.reasons);
}

/// (route-v38) A healing item the leader may not use (a medpac on a droid) is
/// not ordered again: the next healing item is.
#[test]
fn a_healing_item_the_leader_was_refused_is_not_ordered_again() {
    const KIT: ItemId = ItemId(101);
    let mut rig = Rig::new();
    let mut q = heal_results(rig.player, 10, 100, 3);
    if let Some(QueryResult::Inventory(items)) = q
        .iter_mut()
        .find(|r| matches!(r, QueryResult::Inventory(_)))
    {
        let mut kit = items[0].clone();
        kit.item = KIT;
        kit.tag = "repairkit".to_string();
        items.push(kit);
    }
    let kit_options = q.iter().find_map(|r| match r {
        QueryResult::ItemOptions(Some(o)) => Some(ItemOptionsView {
            item: KIT,
            ..o.clone()
        }),
        _ => None,
    });
    q.push(QueryResult::ItemOptions(kit_options));
    let used = |dec: &Decision| {
        dec.commands.iter().find_map(|c| match c {
            CoreCommand::UseItem { item, .. } => Some(*item),
            _ => None,
        })
    };
    let dec = rig.step(10, &[], &q);
    assert_eq!(used(&dec), Some(MEDPAC), "{:?}", dec.reasons);
    let refused = CoreEvent::CommandResult {
        tick: Tick(11),
        id: cotoroid_protocol::CommandId(11),
        outcome: cotoroid_protocol::CommandOutcome::Rejected(
            cotoroid_protocol::RejectReason::CannotUse(cotoroid_protocol::UseRefusal::NotForDroids),
        ),
    };
    let dec = rig.step(11, &[refused], &q);
    assert_eq!(used(&dec), Some(KIT), "{:?}", dec.reasons);
}

/// (route-v85) In the next module the same entity number is somebody else: the
/// medpac a droid leader was refused is ordered for the main character.
#[test]
fn a_refused_healing_item_is_tried_again_in_the_next_module() {
    let mut rig = Rig::new();
    let q = heal_results(rig.player, 10, 100, 3);
    let used = |dec: &Decision| {
        dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::UseItem { item, .. } if *item == MEDPAC))
    };
    assert!(used(&rig.step(10, &[], &q)));
    let refused = CoreEvent::CommandResult {
        tick: Tick(11),
        id: cotoroid_protocol::CommandId(11),
        outcome: cotoroid_protocol::CommandOutcome::Rejected(
            cotoroid_protocol::RejectReason::CannotUse(cotoroid_protocol::UseRefusal::NotForDroids),
        ),
    };
    assert!(!used(&rig.step(11, &[refused], &q)));
    assert!(!used(&rig.step(400, &[], &q)), "not in this module");
    rig.module.module = "m_next".to_string();
    let next = (401..420).any(|tick| used(&rig.step(tick, &[], &q)));
    assert!(next, "the player of the next module is not the droid");
}

/// (route-v39) A reply the plan forbids is not taken while another is offered
/// (the Sith base terminal's overload kills its user).
#[test]
fn a_reply_the_plan_forbids_is_not_taken() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_host @noreply:test_menu:*:5\nmain third gameend\n",
    );
    let dec = rig.step(10, &[], &menu_identity());
    let chosen = chosen_offer(&dec);
    assert!(chosen.is_some() && chosen != Some(1), "{dec:?}");
}

/// (route-v156) A step that names a reply takes it, though an earlier step had
/// to leave it alone (Khoonda: the reply that starts the battle, forbidden
/// while there were tasks left).
#[test]
fn a_reply_the_step_names_is_taken_though_an_earlier_step_forbade_it() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa @noreply:test_menu:*:5\nmain second journal:syn_q>=10 @talk:syn_host @reply:test_menu:*:5\nmain third gameend\n",
    );
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}

/// (route-v173) On the way to another step, a conversation goes by the words of
/// the side step it belongs to, up to the next main one (Nar Shaddaa: a man
/// talked to in passing was answered at random, and his own step found him
/// gone).
#[test]
fn a_talk_in_passing_goes_by_the_words_of_its_own_step() {
    let plan = |between: &str| {
        format!(
            "main first module:end_m01aa\nside near journal:syn_p>=10 @talk:syn_other\n{between}side far journal:syn_q>=10 @talk:syn_host @reply:test_menu:*:5\nmain third gameend\n"
        )
    };
    let mut rig = hinted_menu_rig(&plan(""));
    let dec = rig.step(10, &[], &menu_identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");

    let mut rig = hinted_menu_rig(&plan("main second journal:syn_r>=10\n"));
    let dec = rig.step(10, &[], &menu_identity());
    assert_ne!(
        chosen_offer(&dec),
        Some(1),
        "a later part's words wait: {dec:?}"
    );
}

/// (route-v174) At a later menu without any of the plan's replies, the one the
/// plan names at another entry is taken ("back" at a console that skips what
/// was done before).
#[test]
fn a_reply_the_plan_names_elsewhere_leads_back_to_it() {
    let second_menu = |words: &str| {
        let mut rig = hinted_menu_rig(&format!(
            "main first module:end_m01aa\nmain second journal:syn_z>=10 @talk:syn_host{words}\nmain third gameend\n"
        ));
        // Both replies lead back to a menu.
        for e in ["e0", "e5"] {
            let e = rig
                .graph
                .node(NodeKind::DialogueNode, &format!("dlg:test_menu#{e}"));
            for r in ["r0", "r5"] {
                let r = rig
                    .graph
                    .node(NodeKind::DialogueNode, &format!("dlg:test_menu#{r}"));
                rig.graph.edge(e, EdgeKind::Next, r, "");
            }
        }
        rig.step(10, &[], &menu_identity());
        let menu = rig.snapshot.dialogue.as_mut().expect("a menu");
        menu.entry += 1;
        menu.node.0 += 1;
        chosen_offer(&rig.step(20, &[], &menu_identity()))
    };
    let first = hinted_menu_rig("main first gameend\n")
        .snapshot
        .dialogue
        .expect("a menu")
        .entry;
    let begun = format!(" @reply:test_menu:{first}:0");
    assert_eq!(
        second_menu(&format!("{begun} @reply:test_menu:77:0")),
        Some(0)
    );
    assert_eq!(
        second_menu(&format!("{begun} @reply:test_menu:77:5")),
        Some(1)
    );
}

/// (route-v39) A panel whose use changes the world (a puzzle of panels that
/// toggle each other) is used a few times per module visit, not every tick.
#[test]
fn a_panel_is_used_only_a_few_times_per_visit() {
    let mut rig = chain_rig("m_b");
    let m_b = rig.graph.find("module:m_b").expect("test value");
    let panel_node = rig.graph.node(NodeKind::Object, "obj:m_b/placeable#5");
    rig.graph.set_attr(panel_node, "kind", "placeable");
    rig.graph.edge(m_b, EdgeKind::Contains, panel_node, "");
    let panel = EntityId::new(20, 0);
    let mut desc = door_descriptor(panel, 5);
    desc.kind = EntityKind::Placeable;
    rig.module.entities.push(desc);
    rig.add(panel, EntityKind::Placeable, None);
    let aff = Affordance {
        target: panel,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::Use),
        distance_mm: 900,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: None,
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };
    let q = results(rig.player, vec![aff]);
    let uses = (0..20u64)
        .filter(|i| interacts_with(&rig.step(10 + i, &[], &q), panel))
        .count();
    assert!(uses >= 1, "the panel is tried");
    assert!(uses <= 6, "used {uses} times");
}

/// (route-v39) A store that twice sells nothing the bot counts as healing,
/// with the credits and healing unchanged, no longer draws it back: the way
/// on is taken.
#[test]
fn two_dry_store_visits_end_the_trips_for_healing() {
    let (mut rig, forward, backward) = store_trip_rig();
    let store = EntityId::new(30, 0);
    let gadget = ItemId(901);
    let mut doors = results(
        rig.player,
        vec![
            near_door_affordance(forward, 2_000),
            near_door_affordance(backward, 8_000),
        ],
    );
    doors.push(QueryResult::Credits(100));
    let dec = rig.step(10, &[], &doors);
    assert!(interacts_with(&dec, backward), "{dec:?}");
    let mut window = store_results(
        rig.player,
        Vec::new(),
        vec![stock_options(gadget, ItemUseCategory::Other)],
    );
    window.push(QueryResult::Credits(100));
    let mut tick = 20;
    for _ in 0..2 {
        let ev = [store_opened(store, 100, false, vec![(gadget, 10)])];
        let dec = rig.step(tick, &ev, &window);
        assert_eq!(
            dec.commands,
            vec![CoreCommand::CloseStore { actor: rig.player }],
            "{dec:?}"
        );
        let closed = CoreEvent::StoreClosed {
            tick: Tick(tick + 1),
            store,
        };
        rig.step(tick + 1, &[closed], &doors);
        tick += 10;
    }
    let dec = rig.step(tick, &[], &doors);
    assert!(interacts_with(&dec, forward), "{dec:?}");
}

/// (route-v39) In the module the milestone heads for, a `@go` hint does not
/// walk into a trigger that leads out: on Dantooine's plains the triggers on
/// both sides of a border share a tag, so the hint that led in led back out.
#[test]
fn a_go_hint_does_not_lead_out_of_the_module_it_heads_for() {
    let go_out = |at: &str, go: &str| {
        let mut rig = goal_rig(&format!(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 @at:{at} @go:{go} @talk:syn_npc\nmain third gameend\n"
        ));
        let here = rig.graph.node(NodeKind::Module, "module:end_m01aa");
        let there = rig.graph.node(NodeKind::Module, "module:m_x");
        let tr = rig
            .graph
            .node(NodeKind::Transition, "transition:end_m01aa/trigger#3");
        rig.graph.edge(here, EdgeKind::Contains, tr, "");
        rig.graph.edge(tr, EdgeKind::Leads, there, "");
        let trigger = EntityId::new(30, 0);
        rig.module.entities.push(EntityDescriptor {
            id: trigger,
            kind: EntityKind::Trigger,
            tag: Some("to_x".to_string()),
            template: None,
            model: None,
            head: None,
            git_index: Some(3),
            sound_audio: None,
        });
        let p = Position::new;
        rig.module.polygons.push(cotoroid_protocol::PolygonView {
            entity: trigger,
            points: vec![
                p(20_000, 0, 0),
                p(22_000, 0, 0),
                p(22_000, 2_000, 0),
                p(20_000, 2_000, 0),
            ],
        });
        let npc = EntityId::new(20, 0);
        tagged_creature(&mut rig, npc, "syn_npc");
        let q = results(
            rig.player,
            vec![creature_affordance(npc, 1000, false, true)],
        );
        let dec = rig.step(10, &[], &q);
        dec.reasons.iter().any(|r| r.code == "goal_go")
    };
    assert!(
        !go_out("end_m01aa", "to_x"),
        "the trigger leads out of the destination"
    );
    assert!(
        go_out("m_x", "to_x"),
        "on the way, the trigger is walked into"
    );
    // (route-v120) A hint that names the module means this exit.
    assert!(go_out("end_m01aa", "m_x"), "named, it is taken");
}

/// (route-v41) A milestone's `@heal:N` word tops the party up to N percent
/// out of a fight; without it the top-up stops at 70.
#[test]
fn a_heal_word_tops_the_party_up_further_before_a_hard_fight() {
    let healed_at_75 = |hint: &str| {
        let mut rig = goal_rig(&format!(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 @at:end_m01aa{hint}\nmain third gameend\n"
        ));
        let q = heal_results(rig.player, 75, 100, 5);
        (10..14u64).any(|t| healed(&rig.step(t, &[], &q)))
    };
    assert!(healed_at_75(" @heal:90"), "healed up to 90");
    assert!(
        healed_at_75(" @heal:90:end_m01aa"),
        "healed up to 90 in the named module"
    );
    assert!(
        !healed_at_75(" @heal:90:m_elsewhere"),
        "a word naming another module leaves the top-up at 70"
    );
    assert!(!healed_at_75(""), "75 is above the plain top-up");
}

#[test]
fn a_heal_word_reads_as_a_percent() {
    let plan = cotoroid_playtest::goals::GoalPlan::parse("main grove module:m_a @heal:90\n")
        .expect("a plan");
    assert!(
        plan.milestones()[0]
            .hints
            .contains(&cotoroid_playtest::goals::GoalHint::Heal {
                percent: 90,
                module: None
            })
    );
    let plan = cotoroid_playtest::goals::GoalPlan::parse(
        "main grove module:m_a @heal:90:m_b
",
    )
    .expect("a plan");
    assert!(
        plan.milestones()[0]
            .hints
            .contains(&cotoroid_playtest::goals::GoalHint::Heal {
                percent: 90,
                module: Some("m_b".to_string())
            })
    );
}

/// (route-v41) A single unit of a finite stock entry, once bought, is not
/// ordered again: the next entry is (the Dantooine merchant refused the same
/// medpac twice and the window closed with the credits unspent).
#[test]
fn a_finite_stock_entry_bought_out_is_not_ordered_again() {
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let first = ItemId(900);
    let second = ItemId(902);
    let q = store_results(
        rig.player,
        Vec::new(),
        vec![
            stock_options(first, ItemUseCategory::HealingItem),
            stock_options(second, ItemUseCategory::HealingItem),
        ],
    );
    let mut ev = store_opened(store, 500, false, vec![(first, 160), (second, 160)]);
    if let CoreEvent::StoreOpened { stock, .. } = &mut ev {
        for s in stock.iter_mut() {
            s.infinite = false;
            s.item.stack = 1;
        }
    }
    let dec = rig.step(10, &[ev], &q);
    let bought_first = dec
        .commands
        .iter()
        .find_map(|c| match c {
            CoreCommand::Buy { item, .. } => Some(*item),
            _ => None,
        })
        .expect("a buy");
    let bought = CoreEvent::ItemBought {
        tick: Tick(11),
        store,
        buyer: rig.player,
        item: ItemId(950),
        base_item: 7,
        units: 1,
        price: 160,
        credits: 340,
    };
    let dec = rig.step(11, &[bought], &q);
    let next = dec.commands.iter().find_map(|c| match c {
        CoreCommand::Buy { item, .. } => Some(*item),
        _ => None,
    });
    assert!(next.is_some(), "the other entry is bought: {dec:?}");
    assert_ne!(next, Some(bought_first), "{dec:?}");
}

/// (route-v41) `@wield:TAG` puts the plan's weapon in the leader's main hand
/// out of a fight, and the plan never sells it (the Dantooine saber, which the
/// weapon comparison only weighs against a tough foe, was sold for medpacs).
#[test]
fn a_wield_word_puts_the_plan_weapon_in_hand_and_keeps_it_unsold() {
    const PLAN: &str =
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @wield:g_w_lghtsbr01\n";
    let wields = |plan: Option<&str>, in_combat: bool| {
        let mut rig = plan.map_or_else(Rig::new, goal_rig);
        rig.snapshot.entities[0].in_combat = in_combat;
        let q = gear_results(
            rig.player,
            vec![tagged(60, "G_W_LGHTSBR01", &[4])],
            vec![EquippedView {
                slot: 4,
                item: tagged(61, "rifle", &[4]),
            }],
        );
        // The first tick reads the pack weapon's options (the comparison rule).
        rig.step(10, &[], &q);
        let dec = rig.step(11, &[], &q);
        dec.commands.iter().any(|c| {
            matches!(c, CoreCommand::Equip { actor, item: ItemId(60), slot: 4 } if *actor == rig.player)
        })
    };
    assert!(wields(Some(PLAN), false), "the plan's weapon is wielded");
    assert!(!wields(Some(PLAN), true), "not in a fight");
    assert!(
        !wields(None, false),
        "without the word it stays in the pack"
    );
    let plan = cotoroid_playtest::goals::GoalPlan::parse(PLAN).expect("a plan");
    assert!(plan.unsold_items().contains("g_w_lghtsbr01"));
    // A trailing star matches every tag that starts with the rest.
    let plan = cotoroid_playtest::goals::GoalPlan::parse(
        "main first module:end_m01aa @wield:G_W_LGHTSBR*
",
    )
    .expect("a plan");
    assert!(plan.unsold_items().contains("g_w_lghtsbr*"));
    assert!(cotoroid_playtest::goals::tag_matches(
        "g_w_lghtsbr*",
        "G_W_LGHTSBR03"
    ));
    assert!(!cotoroid_playtest::goals::tag_matches(
        "g_w_lghtsbr*",
        "g_w_blstrrfl001"
    ));
    assert!(!cotoroid_playtest::goals::tag_matches(
        "g_w_lghtsbr01",
        "g_w_lghtsbr03"
    ));
}

/// (route-v128) While somebody of the party is hit and no foe is near, a
/// hunting `@kill` still acts, and no other word of the plan does.
#[test]
fn a_starred_kill_word_acts_while_the_party_is_hit() {
    const FOE: EntityId = EntityId::new(40, 0);
    for (words, acts) in [
        ("@kill:syn_hound*", true),
        ("@kill:syn_hound01a", false),
        ("@talk:syn_hound01a", false),
    ] {
        let mut rig = goal_rig(&format!(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 {words}\nmain third gameend\n"
        ));
        tagged_creature(&mut rig, FOE, "syn_hound01a");
        let mate = EntityId::new(2, 0);
        rig.add(mate, EntityKind::Creature, None);
        rig.snapshot.control.party.push(mate);
        if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == FOE) {
            e.position = Position::new(40_000, 0, 0);
            e.in_combat = true;
        }
        let mut foe = creature_affordance(FOE, 40_000, true, true);
        foe.line_of_sight = Some(false);
        let dec = rig.step(10, &[], &results(rig.player, vec![foe]));
        let named = dec.reasons.iter().any(|r| r.code.starts_with("goal_hint"));
        assert_eq!(named, acts, "{words}: {dec:?}");
    }
}

/// (route-v41) A pick that names a Force power the level offers takes a power
/// pick, as many as the level has (Cure for the Consular player, who otherwise
/// meets the Dantooine grove with no heal but items).
#[test]
fn picks_naming_a_force_power_take_the_levels_power_picks() {
    let plan = BuildPlan::parse("picks:FORCE_POWER_CURE,B").expect("test value");
    let mut view = level_view(3, vec![class_view(4, 1, 4, &["B"])]);
    view.classes[0].powers = vec![row(8, "FORCE_POWER_SPEED"), row(10, "FORCE_POWER_CURE")];
    view.classes[0].power_picks = 1;
    let c = planned_level(&plan, &view).expect("test value");
    assert_eq!(c.powers, [10]);
    assert_eq!(c.feats, [100], "the feat pick still takes the listed feat");
    view.classes[0].power_picks = 0;
    assert!(
        planned_level(&plan, &view)
            .expect("test value")
            .powers
            .is_empty()
    );
}

/// (route-v41) `@kill:PREFIX*` goes for the nearest living creature whose tag
/// starts with the prefix, and attacks a hostile one out of a fight even when
/// it is too far off for an affordance (the Dantooine grove's kath hounds).
#[test]
fn a_starred_kill_word_attacks_the_nearest_living_match() {
    const NEAR: EntityId = EntityId::new(40, 0);
    const FAR: EntityId = EntityId::new(41, 0);
    const OTHER: EntityId = EntityId::new(42, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @kill:syn_hound*\nmain third gameend\n",
    );
    tagged_creature(&mut rig, FAR, "SYN_HOUND02");
    tagged_creature(&mut rig, NEAR, "syn_hound01a");
    tagged_creature(&mut rig, OTHER, "syn_bystander");
    for (id, x) in [(FAR, 60_000), (NEAR, 20_000), (OTHER, 1_000)] {
        if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == id) {
            e.position = Position::new(x, 0, 0);
        }
    }
    let attacked = |dec: &Decision| {
        dec.commands.iter().find_map(|c| match c {
            CoreCommand::Attack { target, .. } => Some(*target),
            _ => None,
        })
    };
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_eq!(attacked(&dec), Some(NEAR), "{:?}", dec.reasons);
    assert!(dec.reasons.iter().any(|r| r.code == "goal_hint_kill"));
    // The nearest one dead, the next is gone for.
    if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == NEAR) {
        e.dead = true;
    }
    // (route-v103) What it carried is taken first.
    let full = results(rig.player, vec![body_affordance(NEAR, 5_000, false)]);
    let dec = rig.step(11, &[], &full);
    assert_eq!(dec.reasons[0].code, "open_body", "{dec:?}");
    let failed = [CoreEvent::InteractionFailed {
        tick: Tick(12),
        action: ActionId(3),
        actor: rig.player,
        target: NEAR,
        reason: cotoroid_protocol::InteractionFailure::TargetGone,
    }];
    assert_eq!(attacked(&rig.step(12, &failed, &q)), Some(FAR));
    // A plain `@kill` keeps its old way: a hostile is left to the fight rules.
    let mut plain = goal_rig(
        "main first module:end_m01aa
main second journal:syn_q>=10 @kill:syn_hound01a
main third gameend
",
    );
    tagged_creature(&mut plain, NEAR, "syn_hound01a");
    if let Some(e) = plain.snapshot.entities.iter_mut().find(|e| e.id == NEAR) {
        e.position = Position::new(20_000, 0, 0);
    }
    let q = results(plain.player, Vec::new());
    assert_eq!(attacked(&plain.step(10, &[], &q)), None);
    let plan = cotoroid_playtest::goals::GoalPlan::parse("main a module:m_a @kill:G_Hound*\n")
        .expect("a plan");
    assert!(
        plan.milestones()[0]
            .hints
            .contains(&cotoroid_playtest::goals::GoalHint::Kill(
                "g_hound*".to_string()
            ))
    );
}

/// (route-v41) `@wait:N` stands the party still out of a fight while the
/// content's regeneration brings it up to N percent, with no medpac for a
/// top-up, and gives the wait up once the hit points stop rising.
#[test]
fn a_wait_word_holds_for_regeneration_until_hit_points_stop_rising() {
    let waits = |plan: &str| {
        let mut rig = chain_rig("m_a");
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"))
            .with_goals(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan"));
        let low = heal_results(rig.player, 50, 100, 5);
        let mut held = 0;
        let mut first_heal = None;
        for tick in 10..10 + 2_000u64 {
            let dec = rig.step(tick, &[], &low);
            if dec.reasons.iter().any(|r| r.code == "rest_wait_regen") {
                held += 1;
            }
            if first_heal.is_none() && healed(&dec) {
                first_heal = Some(tick);
            }
        }
        (held, first_heal)
    };
    let (held, heal) = waits("main a journal:syn_q>=10 @wait:90\nmain b gameend\n");
    assert!(held > 1_000, "held {held}");
    assert!(
        heal.is_some_and(|t| t > 1_500),
        "the top-up waits for the wait to end: {heal:?}"
    );
    let (held, heal) = waits("main a journal:syn_q>=10 @wait:90:m_other\nmain b gameend\n");
    assert_eq!(held, 0, "a wait for another module");
    assert!(heal.is_some_and(|t| t < 100), "{heal:?}");
}

/// (route-v135) The party does not stand still to regenerate while a living
/// creature the plan spares has just hit it.
#[test]
fn a_party_that_is_shot_at_does_not_rest() {
    for (hit, rests) in [(false, true), (true, false)] {
        let droid = EntityId::new(70, 0);
        let mut rig = chain_rig("m_a");
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d")).with_goals(
            cotoroid_playtest::goals::GoalPlan::parse(
                "main a journal:syn_q>=10 @wait:90 @spare:syn_droid\nmain b gameend\n",
            )
            .expect("a plan"),
        );
        tagged_creature(&mut rig, droid, "syn_droid");
        let low = heal_results(rig.player, 50, 100, 5);
        let mut shot = effect_damage(10, 30, droid);
        if let CoreEvent::Damaged { target, .. } = &mut shot {
            *target = rig.player;
        }
        let events = if hit { vec![shot] } else { Vec::new() };
        let mut held = waits_for_regeneration(&rig.step(10, &events, &low));
        for tick in 11..20u64 {
            held |= waits_for_regeneration(&rig.step(tick, &[], &low));
        }
        assert_eq!(held, rests, "hit {hit}");
    }
}

/// (route-v177) Nor later on that visit, once the shooting has stopped: the run
/// goes on to its end.
#[test]
fn a_run_past_spared_foes_that_has_begun_does_not_stop_to_rest() {
    for (hit, rests) in [(false, true), (true, false)] {
        let droid = EntityId::new(70, 0);
        let mut rig = chain_rig("m_a");
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d")).with_goals(
            cotoroid_playtest::goals::GoalPlan::parse(
                "main a journal:syn_q>=10 @wait:90 @spare:syn_droid\nmain b gameend\n",
            )
            .expect("a plan"),
        );
        tagged_creature(&mut rig, droid, "syn_droid");
        let hurt = heal_results(rig.player, 80, 100, 5);
        let mut shot = effect_damage(10, 10, droid);
        if let CoreEvent::Damaged { target, .. } = &mut shot {
            *target = rig.player;
        }
        let events = if hit { vec![shot] } else { Vec::new() };
        rig.step(10, &events, &hurt);
        let held = (5_000..5_010u64)
            .filter(|t| waits_for_regeneration(&rig.step(*t, &[], &hurt)))
            .count();
        assert_eq!(held > 0, rests, "hit {hit}");
    }
}

/// (route-v43) A hostile more than 30 m off that has not hit the party is not
/// chased in a fight, whatever it is doing; a nearer one is (the Lower Sewers
/// were one fight end to end, with chases of 60 to 120 m).
#[test]
fn a_far_hostile_that_has_not_hit_the_party_is_not_chased_in_a_fight() {
    let target_at = |distance_mm: u64| {
        let mut rig = Rig::new();
        rig.snapshot.entities[0].in_combat = true;
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == foe) {
            e.in_combat = true;
        }
        let q = results(
            rig.player,
            vec![creature_affordance(foe, distance_mm, true, false)],
        );
        let dec = rig.step(10, &[], &q);
        dec.reasons
            .iter()
            .any(|r| r.code == "pursue_hostile_in_combat")
    };
    assert!(target_at(20_000), "a fight within 30 m is chased");
    assert!(!target_at(40_000), "one beyond 30 m is not");
}

/// (route-v151) A hurt party whose plan has it wait does not go after a foe in
/// the next room, though its combat flag is up: it rests where it is. One in
/// sight is fought.
#[test]
fn a_hurt_party_does_not_go_after_a_foe_out_of_sight() {
    let code = |plan: &str, seen: bool| {
        let mut rig = chain_rig("m_a");
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"))
            .with_goals(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan"));
        let foe = EntityId::new(8, 0);
        rig.add(foe, EntityKind::Creature, None);
        for e in &mut rig.snapshot.entities {
            e.in_combat |= e.id == foe || e.id == rig.player;
        }
        let mut q = heal_results(rig.player, 80, 100, 0);
        q[1] = QueryResult::Affordances(vec![creature_affordance(foe, 11_000, true, seen)]);
        let mut dec = rig.step(10, &[], &q);
        for tick in 11..16 {
            dec = rig.step(tick, &[], &q);
        }
        (
            waits_for_regeneration(&dec),
            dec.goal.is_some_and(|g| g.kind == "combat"),
        )
    };
    let wait = "main a journal:syn_q>=10 @wait:95\nmain b gameend\n";
    assert_eq!(code(wait, false), (true, false));
    assert_eq!(code(wait, true), (false, true));
    let plain = "main a journal:syn_q>=10\nmain b gameend\n";
    assert_eq!(code(plain, false), (false, true));
}

/// (route-v43) With the plan unchanged for 6,000 ticks, the hostiles left in
/// the module are hunted before the explorer (a group that never moves stood
/// between the party and Zaalbar, and the explorer never ran dry).
#[test]
fn hostiles_left_are_hunted_once_the_plan_has_stalled() {
    const PLAN: &str = "main first module:end_m01aa
main second journal:syn_q>=10
main third gameend
";
    let foe = EntityId::new(8, 0);
    let code_with_foe = |rig: &mut Rig, tick: u64| {
        rig.add(foe, EntityKind::Creature, None);
        let q = results(
            rig.player,
            vec![creature_affordance(foe, 50_000, true, true)],
        );
        let dec = rig.step(tick, &[], &q);
        dec.reasons
            .iter()
            .map(|r| r.code.clone())
            .find(|c| c.starts_with("hunt"))
    };
    // Fresh: the foe waits for the end of the list.
    let mut fresh = goal_rig(PLAN);
    assert_eq!(
        code_with_foe(&mut fresh, 10).as_deref(),
        Some("hunt_hostile")
    );
    // Nothing has changed for 6,000 ticks: it is hunted ahead of the explorer.
    let mut stalled = goal_rig(PLAN);
    let idle = results(stalled.player, Vec::new());
    let _ = stalled.step(10, &[], &idle);
    let _ = stalled.step(3_000, &[], &idle);
    assert_eq!(
        code_with_foe(&mut stalled, 6_200).as_deref(),
        Some("hunt_when_stalled")
    );
}

// ---- route-v45 ----------------------------------------------------------------

/// (route-v45) The party screen takes the companion seen with the most hit
/// points first (a front-liner), before the ordinary order fills the rest.
#[test]
fn the_toughest_companion_seen_is_picked_first_at_the_party_screen() {
    use cotoroid_protocol::{
        AvailableNpcView, CharacterStatusView, PartySelectionView, PartySlotView, PartyView,
        PlayContext,
    };
    let mut rig = Rig::new();
    let soldier = EntityId::new(30, 0);
    let wookiee = EntityId::new(31, 0);
    for e in [soldier, wookiee] {
        rig.add(e, EntityKind::Creature, None);
        rig.snapshot.control.party.push(e);
    }
    let available = |npc: i32, entity: EntityId| AvailableNpcView {
        npc,
        selectable: true,
        entity: Some(entity),
        in_party: true,
    };
    let sheet = |actor: EntityId, max_hp: i32| {
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor,
            alive: true,
            current_hp: max_hp,
            max_hp,
            pending_level: None,
            skills: Default::default(),
            current_action: None,
        }))
    };
    let q = vec![
        QueryResult::Party(PartyView {
            leader: Some(rig.player),
            members: vec![rig.player, soldier, wookiee],
            max_members: 3,
            solo: false,
            available: vec![available(2, soldier), available(8, wookiee)],
        }),
        status(rig.player, None),
        sheet(soldier, 60),
        sheet(wookiee, 82),
    ];
    let _ = rig.step(1, &[], &q);
    rig.snapshot.control.context = PlayContext::PartySelection;
    let slot = |npc: i32| PartySlotView {
        npc,
        template: None,
        selectable: true,
        forced: false,
        chosen: false,
        entity: None,
        stance: cotoroid_protocol::PartyStance::Balanced,
    };
    let view = PartySelectionView {
        exit_script: String::new(),
        forced: Vec::new(),
        max_picks: 2,
        slots: vec![slot(2), slot(6), slot(8)],
    };
    let d = rig.step(2, &[], &[QueryResult::PartySelection(Some(view))]);
    let picked = d.commands.iter().find_map(|c| match c {
        CoreCommand::ChooseParty { members } => Some(members.clone()),
        _ => None,
    });
    // Before route-v45 the id order picked 2 and 6 and left the Wookiee out.
    // Since route-v46 companion 6, never seen, is tried beside him.
    assert_eq!(picked, Some(vec![6, 8]), "{:?}", d.reasons);
}

/// (route-v46) A companion that joins through the party screen has no body
/// until picked, so its hit points cannot be read there: it is tried once
/// (Zaalbar after the sewers) rather than left out for the one already known.
#[test]
fn a_companion_never_seen_is_tried_at_the_party_screen() {
    use cotoroid_protocol::{
        AvailableNpcView, CharacterStatusView, PartySelectionView, PartySlotView, PartyView,
        PlayContext,
    };
    let mut rig = Rig::new();
    let soldier = EntityId::new(30, 0);
    rig.add(soldier, EntityKind::Creature, None);
    rig.snapshot.control.party.push(soldier);
    let q = vec![
        QueryResult::Party(PartyView {
            leader: Some(rig.player),
            members: vec![rig.player, soldier],
            max_members: 3,
            solo: false,
            available: vec![AvailableNpcView {
                npc: 2,
                selectable: true,
                entity: Some(soldier),
                in_party: true,
            }],
        }),
        status(rig.player, None),
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: soldier,
            alive: true,
            current_hp: 72,
            max_hp: 72,
            pending_level: None,
            skills: Default::default(),
            current_action: None,
        })),
    ];
    let _ = rig.step(1, &[], &q);
    rig.snapshot.control.context = PlayContext::PartySelection;
    let slot = |npc: i32, forced: bool| PartySlotView {
        npc,
        template: None,
        selectable: true,
        forced,
        chosen: false,
        entity: None,
        stance: cotoroid_protocol::PartyStance::Balanced,
    };
    let view = PartySelectionView {
        exit_script: String::new(),
        forced: vec![6],
        max_picks: 2,
        slots: vec![slot(2, false), slot(6, true), slot(8, false)],
    };
    let d = rig.step(2, &[], &[QueryResult::PartySelection(Some(view))]);
    let picked = d.commands.iter().find_map(|c| match c {
        CoreCommand::ChooseParty { members } => Some(members.clone()),
        _ => None,
    });
    // Route-v45 took the soldier it knew (72 hit points) and never met the
    // Wookiee.
    assert_eq!(picked, Some(vec![6, 8]), "{:?}", d.reasons);
}

/// (route-v45) A container far off and out of sight is swept: the owner loots
/// every container of an area.
fn far_container(rig: &mut Rig, distance_mm: u64) -> Vec<QueryResult> {
    let chest = EntityId::new(17, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    vec![
        status(rig.player, None),
        QueryResult::Affordances(vec![Affordance {
            target: chest,
            kind: EntityKind::Placeable,
            action: Some(DefaultAction::OpenContainer),
            distance_mm,
            in_range: false,
            line_of_sight: Some(false),
            hostile: None,
            open: Some(false),
            locked: Some(false),
            unavailable: None,
            extra: Vec::new(),
        }]),
        QueryResult::Journal(Vec::new()),
    ]
}

#[test]
fn a_far_container_out_of_sight_is_swept() {
    let mut rig = Rig::new();
    let q = far_container(&mut rig, 60_000);
    let d = rig.step(10, &[], &q);
    assert!(
        d.commands.iter().any(
            |c| matches!(c, CoreCommand::Interact { target, .. } if *target == EntityId::new(17, 0))
        ),
        "{:?}",
        d.reasons
    );
}

#[test]
fn the_sweep_ends_when_the_visit_has_used_its_time() {
    let mut rig = Rig::new();
    let q = far_container(&mut rig, 60_000);
    // The visit starts at the first look.
    let _ = rig.step(10, &[], &[status(rig.player, None)]);
    let d = rig.step(10 + 36_000, &[], &q);
    assert!(
        !d.commands.iter().any(
            |c| matches!(c, CoreCommand::Interact { target, .. } if *target == EntityId::new(17, 0))
        ),
        "{:?}",
        d.reasons
    );
}

/// (route-v45) A companion that joins through the party screen has never
/// been a member: its hit points are read on the screen before the choice.
#[test]
fn the_offered_companions_hit_points_are_read_before_the_choice() {
    use cotoroid_protocol::{CharacterStatusView, PartySelectionView, PartySlotView, PlayContext};
    let mut rig = Rig::new();
    let soldier = EntityId::new(30, 0);
    let wookiee = EntityId::new(31, 0);
    rig.snapshot.control.context = PlayContext::PartySelection;
    let slot = |npc: i32, entity: EntityId| PartySlotView {
        npc,
        template: None,
        selectable: true,
        forced: false,
        chosen: false,
        entity: Some(entity),
        stance: cotoroid_protocol::PartyStance::Balanced,
    };
    let view = PartySelectionView {
        exit_script: String::new(),
        forced: Vec::new(),
        max_picks: 2,
        slots: vec![slot(2, soldier), slot(8, wookiee)],
    };
    let first = rig.step(2, &[], &[QueryResult::PartySelection(Some(view.clone()))]);
    assert_eq!(first.reasons[0].code, "query_party_candidates");
    assert_eq!(first.queries.len(), 3);
    let sheet = |actor: EntityId, max_hp: i32| {
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor,
            alive: true,
            current_hp: max_hp,
            max_hp,
            pending_level: None,
            skills: Default::default(),
            current_action: None,
        }))
    };
    let d = rig.step(
        3,
        &[],
        &[
            QueryResult::PartySelection(Some(view)),
            sheet(soldier, 60),
            sheet(wookiee, 82),
        ],
    );
    let picked = d.commands.iter().find_map(|c| match c {
        CoreCommand::ChooseParty { members } => Some(members.clone()),
        _ => None,
    });
    assert_eq!(picked, Some(vec![8, 2]), "{:?}", d.reasons);
}

#[test]
fn junk_the_game_lists_as_no_upgrade_fit_is_sold() {
    // Junk pays for medpacs (route-v37's sale for healing).
    let mut rig = Rig::new();
    let store = EntityId::new(30, 0);
    let junk = ItemView {
        tag: "junk".to_string(),
        base_item: 65,
        ..pack_item(62, &[])
    };
    let dec = store_visit_decision(&mut rig, store, 10, vec![junk], Vec::new());
    assert!(
        dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Sell { .. })),
        "{dec:?}"
    );
}

/// (route-v158) What no slot takes is kept unless it is known junk: spikes,
/// parts, mines, crystals, upgrades and plot items cost far more to buy back.
#[test]
fn spikes_parts_and_upgrades_are_not_sold() {
    for base in [11, 56, 58, 59, 60, 64, 96, 101] {
        let mut rig = Rig::new();
        let store = EntityId::new(30, 0);
        let useful = ItemView {
            base_item: base,
            stack: 9,
            ..pack_item(62, &[])
        };
        let dec = store_visit_decision(&mut rig, store, 10, vec![useful], Vec::new());
        assert!(
            !dec.commands
                .iter()
                .any(|c| matches!(c, CoreCommand::Sell { .. })),
            "base {base}: {dec:?}"
        );
    }
}

/// (route-v158) A weapon a little worse than the one in hand is kept while its
/// empty upgrade slots could make it the better one, and sold when they could
/// not or are filled. A lightsaber is never sold.
#[test]
fn a_weapon_that_upgrades_could_make_better_is_kept() {
    use cotoroid_protocol::{InstalledUpgradeView, UpgradeItemView, UpgradeSlotView};
    let weapon = ItemId(60);
    let slots = |filled: bool| {
        (0..2u8)
            .map(|slot| UpgradeSlotView {
                slot,
                upgrade_type: 1,
                installed: filled.then(|| InstalledUpgradeView {
                    row: 1,
                    base_item: 101,
                    tag: String::new(),
                    text: cotoroid_protocol::ItemText::default(),
                }),
                fits: Vec::new(),
                kind: Default::default(),
            })
            .collect::<Vec<_>>()
    };
    for (worse_by, filled, base, sold) in [
        (-40, false, 7, false),
        (-40, true, 7, true),
        (-400, false, 7, true),
        (-400, true, 8, false),
    ] {
        let mut rig = Rig::new();
        let store = EntityId::new(30, 0);
        let it = ItemView {
            base_item: base,
            ..pack_item(60, &[4])
        };
        let view = QueryResult::UpgradeItem(Some(UpgradeItemView {
            item: it.clone(),
            equipped_by: None,
            slots: slots(filled),
            gates: Vec::new(),
        }));
        let dec = store_visit_decision(
            &mut rig,
            store,
            10,
            vec![it],
            vec![gear_comparison(weapon, Some(worse_by)), view],
        );
        assert_eq!(
            dec.commands == sells(&rig, store, weapon),
            sold,
            "{worse_by} {filled} {base}: {dec:?}"
        );
    }
}

/// (route-v192) While a companion is away, the two best guns and the two best
/// melee weapons of the pack stay for them, though nobody present wants them;
/// the worst is sold. With everyone there, or nobody else to pick, all go.
#[test]
fn the_best_spare_weapons_stay_for_the_companions_who_are_away() {
    use cotoroid_protocol::{AvailableNpcView, PartyView};
    let first_sale = |away: Option<bool>, unread: bool| {
        let mut rig = Rig::new();
        let store = EntityId::new(30, 0);
        let of = |id: u32, base_item: i32| ItemView {
            base_item,
            ..pack_item(id, &[4])
        };
        // The good rifle comes first, so it would be the first one sold.
        let pack = vec![of(60, 77), of(61, 14), of(62, 21), of(63, 2), of(64, 3)];
        let mut extra = vec![
            gear_comparison(ItemId(60), Some(-10)),
            gear_comparison(ItemId(61), Some(-90)),
            gear_comparison(ItemId(63), Some(-300)),
            gear_comparison(ItemId(64), Some(-400)),
        ];
        if !unread {
            extra.push(gear_comparison(ItemId(62), Some(-20)));
        }
        if let Some(selectable) = away {
            let party = QueryResult::Party(PartyView {
                leader: Some(rig.player),
                members: vec![rig.player],
                max_members: 3,
                solo: false,
                available: vec![AvailableNpcView {
                    npc: 5,
                    selectable,
                    entity: None,
                    in_party: false,
                }],
            });
            let _ = rig.step(1, &[], &[party, status(rig.player, None)]);
        }
        let dec = store_visit_decision(&mut rig, store, 10, pack, extra);
        let sold = dec.commands.iter().find_map(|c| match c {
            CoreCommand::Sell { item, .. } => Some(*item),
            _ => None,
        });
        (sold, dec)
    };
    assert_eq!(first_sale(Some(true), false).0, Some(ItemId(61)));
    assert_eq!(first_sale(None, false).0, Some(ItemId(60)));
    assert_eq!(first_sale(Some(false), false).0, Some(ItemId(60)));
    // The ranking waits for the options of every gun.
    let (sold, dec) = first_sale(Some(true), true);
    assert_eq!(sold, None, "{dec:?}");
    assert!(
        dec.queries.iter().any(|q| matches!(
            q,
            Query::ItemOptions { item, .. } if *item == ItemId(62)
        )),
        "{dec:?}"
    );
}

/// (route-v158) Of armour, belts, implants and droid parts nobody present is
/// better off with, two of a kind stay for the others; the rest is sold.
#[test]
fn two_of_a_kind_of_weak_gear_are_kept() {
    for (stack, sold) in [(1, None), (2, None), (5, Some(3))] {
        let mut rig = Rig::new();
        let store = EntityId::new(30, 0);
        let belt = ItemId(60);
        let it = ItemView {
            base_item: 47,
            stack,
            ..pack_item(60, &[10])
        };
        let QueryResult::ItemOptions(Some(mut opts)) = gear_comparison(belt, Some(-1)) else {
            unreachable!()
        };
        opts.equipment[0].slot = 10;
        let dec = store_visit_decision(
            &mut rig,
            store,
            10,
            vec![it],
            vec![QueryResult::ItemOptions(Some(opts))],
        );
        let got = dec.commands.iter().find_map(|c| match c {
            CoreCommand::Sell { count, .. } => Some(*count),
            _ => None,
        });
        assert_eq!(got, sold, "a stack of {stack}: {dec:?}");
    }
}

/// (route-v45) With a stock short of thirty and credits to spare, the party
/// goes to restock; with fewer credits it goes on.
fn restock_decision(credits: u32) -> (Decision, EntityId, EntityId) {
    let (mut rig, forward, backward) = store_trip_rig();
    let mut q = heal_results(rig.player, 100, 100, 15);
    for r in &mut q {
        if let QueryResult::Affordances(affs) = r {
            affs.push(near_door_affordance(forward, 2_000));
            affs.push(near_door_affordance(backward, 8_000));
        }
    }
    q.push(QueryResult::Credits(credits));
    // The pack is read first, then the doors.
    let _ = rig.step(10, &[], &q);
    (rig.step(11, &[], &q), forward, backward)
}

#[test]
fn a_short_stock_with_credits_to_spare_goes_to_restock() {
    let (dec, forward, backward) = restock_decision(600);
    assert!(interacts_with(&dec, backward), "{dec:?}");
    assert!(!interacts_with(&dec, forward));
    let (dec, forward, backward) = restock_decision(100);
    assert!(interacts_with(&dec, forward), "{dec:?}");
    assert!(!interacts_with(&dec, backward));
}

#[test]
fn a_far_container_a_hostile_guards_is_not_swept() {
    assert!(!guarded_sweep(62_000));
    // The same hostile far from the chest leaves it to the sweep.
    assert!(guarded_sweep(200_000));
}

fn guarded_sweep(rancor_x: i64) -> bool {
    let mut rig = Rig::new();
    let mut q = far_container(&mut rig, 60_000);
    let chest = EntityId::new(17, 0);
    let rancor = EntityId::new(18, 0);
    rig.add(rancor, EntityKind::Creature, None);
    for e in &mut rig.snapshot.entities {
        if e.id == chest {
            e.position = Position::new(60_000, 0, 0);
        } else if e.id == rancor {
            e.position = Position::new(rancor_x, 0, 0);
        }
    }
    for r in &mut q {
        if let QueryResult::Affordances(affs) = r {
            affs.push(creature_affordance(
                rancor,
                rancor_x.unsigned_abs(),
                true,
                false,
            ));
        }
    }
    let d = rig.step(10, &[], &q);
    d.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == chest))
}

// ---- route-v50: bash retries, bash focus, reply order ------------------------------

/// The bot's cap of Bash orders on one locked object (`MAX_BASH_ATTEMPTS`).
const BASH_ORDERS: usize = 4;

fn with_bash(mut aff: Affordance) -> Affordance {
    aff.extra.push(cotoroid_protocol::ExtraAction {
        action: cotoroid_protocol::ObjectAction::Bash,
        unavailable: None,
    });
    aff
}

fn is_bash(dec: &Decision, target: EntityId) -> bool {
    dec.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::Bash { target: t, .. } if *t == target))
}

#[test]
fn a_locked_door_is_bashed_again_up_to_the_cap_and_no_more() {
    let (mut rig, locked, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            with_bash(far_door_affordance(locked, true)),
            far_door_affordance(side, false),
        ],
    );
    let mut bashes = 0;
    for tick in 10..80 {
        if is_bash(&rig.step(tick, &[], &q), locked) {
            bashes += 1;
        }
    }
    assert_eq!(bashes, BASH_ORDERS, "one order was the old limit");
}

/// A hostile out of sight, `in_combat`, and no door to work on.
fn unseen_hostile_rig() -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let foe = EntityId::new(15, 0);
    rig.snapshot.entities[0].in_combat = true;
    rig.add(foe, EntityKind::Creature, None);
    let q = results(
        rig.player,
        vec![creature_affordance(foe, 24_000, true, false)],
    );
    (rig, foe, q)
}

/// The bot's window after a Bash order (`BASH_FOCUS_TICKS`).
const BASH_FOCUS: u64 = 1_200;

#[test]
fn a_hostile_out_of_sight_is_not_pursued_just_after_a_bash_order() {
    let (mut rig, foe, q) = unseen_hostile_rig();
    // The control: without a bash the hostile is pursued (see the test above).
    assert!(has_attack(&rig.step(5, &[], &q)));
    let (mut rig, foe2, _) = unseen_hostile_rig();
    assert_eq!(foe, foe2);
    // A bash order on a locked door starts the window.
    let door = EntityId::new(34, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let with_door = results(rig.player, vec![with_bash(locked_door_affordance(door))]);
    let mut bashed_at = None;
    for tick in 10..30 {
        if is_bash(&rig.step(tick, &[], &with_door), door) {
            bashed_at = Some(tick);
            break;
        }
    }
    let bashed_at = bashed_at.expect("a bash order is given");
    let dec = rig.step(bashed_at + 1, &[], &q);
    assert!(!has_attack(&dec), "{dec:?}");
}

#[test]
fn a_hostile_in_sight_is_still_attacked_during_the_bash_window() {
    let mut rig = Rig::new();
    let door = EntityId::new(34, 0);
    let foe = EntityId::new(15, 0);
    rig.add(door, EntityKind::Door, Some(false));
    rig.add(foe, EntityKind::Creature, None);
    rig.snapshot.entities[0].in_combat = true;
    let with_door = results(rig.player, vec![with_bash(locked_door_affordance(door))]);
    let mut bashed_at = None;
    for tick in 10..30 {
        if is_bash(&rig.step(tick, &[], &with_door), door) {
            bashed_at = Some(tick);
            break;
        }
    }
    let bashed_at = bashed_at.expect("a bash order is given");
    let q = results(
        rig.player,
        vec![creature_affordance(foe, 4_000, true, true)],
    );
    let dec = rig.step(bashed_at + 1, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, foe)], "{dec:?}");
}

#[test]
fn the_bash_window_closes_and_the_unseen_hostile_is_pursued_again() {
    let mut rig = Rig::new();
    let door = EntityId::new(34, 0);
    let foe = EntityId::new(15, 0);
    rig.add(door, EntityKind::Door, Some(false));
    rig.add(foe, EntityKind::Creature, None);
    rig.snapshot.entities[0].in_combat = true;
    let with_door = results(rig.player, vec![with_bash(locked_door_affordance(door))]);
    let mut bashed_at = None;
    for tick in 10..30 {
        if is_bash(&rig.step(tick, &[], &with_door), door) {
            bashed_at = Some(tick);
            break;
        }
    }
    let bashed_at = bashed_at.expect("a bash order is given");
    let q = results(
        rig.player,
        vec![creature_affordance(foe, 24_000, true, false)],
    );
    let dec = rig.step(bashed_at + BASH_FOCUS + 1, &[], &q);
    assert!(has_attack(&dec), "{dec:?}");
}

/// A computer-like conversation `test_menu`: entry 0 offers replies 0, 1, 2.
/// Reply 0 ends the talk; reply 1 runs an unlocking script and ends it; reply
/// 2 leads on to entry 3.
fn unlock_menu_graph() -> PlotGraph {
    let mut graph = PlotGraph::new("test");
    let e0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    let r0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    let r1 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r1");
    let r2 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r2");
    let e3 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e3");
    let open = graph.node(NodeKind::Script, "script:syn_open");
    graph.set_attr(open, "unlocks", "true");
    graph.edge(e0, EdgeKind::Next, r0, "");
    graph.edge(e0, EdgeKind::Next, r1, "");
    graph.edge(e0, EdgeKind::Next, r2, "");
    graph.edge(r1, EdgeKind::RunsScript, open, "action");
    graph.edge(r2, EdgeKind::Next, e3, "");
    graph
}

/// The position in the menu of the reply `SelectReply` names.
fn chosen_reply(dec: &Decision) -> Option<u32> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::SelectReply { reply, .. } => Some(*reply),
        _ => None,
    })
}

fn menu_pick(replies: &[u32]) -> Option<u32> {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, replies);
    rig.graph = unlock_menu_graph();
    chosen_reply(&rig.step(10, &[], &menu_identity()))
}

#[test]
fn of_alike_replies_the_one_nearest_an_unlock_comes_first() {
    // Replies 0 and 1 both end the talk; only reply 1 unlocks.
    assert_eq!(menu_pick(&[0, 1]), Some(1));
}

#[test]
fn of_alike_replies_one_that_keeps_the_talk_going_comes_before_one_that_ends_it() {
    // Reply 0 ends the conversation, reply 2 leads on to another entry.
    assert_eq!(
        menu_pick(&[0, 2]),
        Some(1),
        "the offered position of reply 2"
    );
}

#[test]
fn an_unlock_comes_before_a_reply_that_merely_continues() {
    // The unlock depth outranks the ending flag in the tie order.
    assert_eq!(menu_pick(&[2, 1]), Some(1));
}

// ---- route-v51: bursting creatures, worn item powers, loops, openers ---------------

const MINE_REACH: u32 = 3_000;

/// A graph with one creature template, `syn_mine`, whose heartbeat script
/// damages in a shape of `shape_mm` and destroys the creature.
fn mine_graph(shape_mm: u32) -> PlotGraph {
    let mut graph = PlotGraph::new("test");
    let obj = graph.node(NodeKind::Object, "obj:end_m01aa/syn_mine_1");
    graph.set_attr(obj, "kind", "creature");
    graph.set_attr(obj, "template", "syn_mine");
    let script = graph.node(NodeKind::Script, "script:syn_mine_hb");
    graph.set_attr(script, "damages", "true");
    graph.set_attr(script, "destroys_self", "true");
    graph.set_attr(script, "shape_mm", shape_mm.to_string());
    graph.edge(obj, EdgeKind::RunsScript, script, "ScriptHeartbeat");
    graph
}

/// A leader at the origin on a wide floor, a hostile `syn_mine` at `x`, in
/// combat.
fn mine_rig(x: i64, template: &str, shape_mm: u32) -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let mine = EntityId::new(21, 0);
    rig.graph = mine_graph(shape_mm);
    rig.module.walkmesh = square_mesh(-30_000, -30_000, 30_000, 30_000);
    rig.module.entities.push(EntityDescriptor {
        id: mine,
        kind: EntityKind::Creature,
        tag: Some("mine".to_string()),
        template: Some(template.to_string()),
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(mine, EntityKind::Creature, None);
    for e in &mut rig.snapshot.entities {
        if e.id == mine {
            e.position = Position::new(x, 0, 70);
        }
    }
    rig.snapshot.entities[0].in_combat = true;
    let q = results(
        rig.player,
        vec![creature_affordance(mine, x.unsigned_abs(), true, true)],
    );
    (rig, mine, q)
}

fn move_target(dec: &Decision) -> Option<Position> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::MoveIntent { target, .. } => Some(*target),
        _ => None,
    })
}

fn ranged_preview(actor: EntityId, target: EntityId, ranged: bool) -> QueryResult {
    let QueryResult::AttackPreview(Ok(mut view)) = preview(actor, target, None, 60, 1) else {
        unreachable!()
    };
    view.ranged = ranged;
    QueryResult::AttackPreview(Ok(view))
}

#[test]
fn the_leader_steps_away_from_a_bursting_creature_within_its_reach() {
    // Inside reach + 2,500 mm: it walks straight away, over the floor.
    let (mut rig, mine, q) = mine_rig(i64::from(MINE_REACH) + 2_000, "syn_mine", MINE_REACH);
    let dec = rig.step(10, &[], &q);
    let target = move_target(&dec).unwrap_or_else(|| panic!("no step away: {dec:?}"));
    assert!(target.x_mm < 0, "away from the creature at +x: {target:?}");
    assert!(!has_attack(&dec), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "keep_clear_of_burst");
    assert_eq!(dec.goal.as_ref().and_then(|g| g.entity_id), Some(mine));
}

#[test]
fn a_bursting_creature_beyond_reach_and_margin_is_not_avoided() {
    let (mut rig, _, q) = mine_rig(i64::from(MINE_REACH) + 3_000, "syn_mine", MINE_REACH);
    let dec = rig.step(10, &[], &q);
    assert!(
        dec.reasons
            .iter()
            .all(|r| !r.code.starts_with("keep_clear")),
        "{dec:?}"
    );
}

#[test]
fn a_creature_the_graph_does_not_say_bursts_is_attacked_as_before() {
    let (mut rig, mine, q) = mine_rig(1_500, "syn_rat", MINE_REACH);
    let dec = rig.step(10, &[], &q);
    assert!(
        dec.reasons
            .iter()
            .all(|r| !r.code.starts_with("keep_clear")),
        "{dec:?}"
    );
    assert_eq!(dec.commands, vec![attack(rig.player, mine)], "{dec:?}");
}

/// The bursting hostile at `x`, in sight and in combat: what the leader does
/// with no answer, a melee answer and a ranged answer to the attack preview.
fn burst_attack_outcomes(x: i64) -> (bool, bool, bool, bool) {
    let (mut rig, mine, q) = mine_rig(x, "syn_mine", MINE_REACH);
    // The first look learns the hostile; the next round 0 asks the preview.
    let _ = rig.step(9, &[], &q);
    let round0 = rig.step(10, &[], &[]);
    let none = rig.step(10, &[], &q);
    let asked = round0
        .queries
        .iter()
        .any(|q| matches!(q, Query::AttackPreview { target, .. } if *target == mine));
    let mut melee = q.clone();
    melee.push(ranged_preview(rig.player, mine, false));
    let melee_dec = rig.step(11, &[], &melee);
    let (mut rig, mine, q) = mine_rig(x, "syn_mine", MINE_REACH);
    let mut ranged = q.clone();
    ranged.push(ranged_preview(rig.player, mine, true));
    let ranged_dec = rig.step(10, &[], &ranged);
    (
        has_attack(&none),
        asked,
        has_attack(&melee_dec),
        has_attack(&ranged_dec),
    )
}

#[test]
fn the_attack_preview_of_a_bursting_hostile_is_asked_and_a_ranged_answer_allows_the_attack() {
    let (_, asked, _, ranged) = burst_attack_outcomes(6_000);
    assert!(asked, "the attack preview is asked for");
    assert!(ranged, "not attacked although the preview says ranged");
}

/// BUG (route-v51): `rule_hunt_leftover` and `rule_hunt_when_stalled` pick
/// from `fight.hostiles`, which `may_attack` does not filter (only `engaged`
/// is), so a bursting hostile with no answer, or a melee answer, is still
/// hunted in melee by `hunt_hostile` when nothing else is left to do.
#[test]
fn a_bursting_hostile_is_not_attacked_in_melee() {
    for x in [6_000, 12_000] {
        let (without_answer, _, melee, _) = burst_attack_outcomes(x);
        assert!(!without_answer, "x={x}: hunted with no answer");
        assert!(!melee, "x={x}: hunted although the preview says melee");
    }
}
#[test]
fn a_graph_shape_beyond_the_cap_makes_no_creature_burst() {
    // 10,001 mm is not a burst of a mine but a whole-area search.
    let (mut rig, mine, q) = mine_rig(1_500, "syn_mine", 10_001);
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.commands, vec![attack(rig.player, mine)], "{dec:?}");
}

// ---- worn item powers ----

const ARM: ItemId = ItemId(410);

fn arm_options(creature: bool, category: ItemUseCategory, charges: Option<i32>) -> QueryResult {
    QueryResult::ItemOptions(Some(ItemOptionsView {
        item: ARM,
        activation_power: Some(90),
        raw_talent_category: Some(1),
        use_category: category,
        legal_target_kinds: LegalTargetKinds {
            self_target: !creature,
            creature,
            placeable: false,
            door: false,
            item: false,
        },
        charges,
        stack_size: 1,
        equipment: Vec::new(),
    }))
}

fn arm_item() -> ItemView {
    let mut item = pack_item(ARM.0, &[3]);
    item.tag = "arm".to_string();
    item
}

/// A leader in a fight with a hostile in sight, wearing the arm.
fn arm_rig() -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let foe = EntityId::new(8, 0);
    rig.add(foe, EntityKind::Creature, None);
    rig.snapshot.entities[0].in_combat = true;
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(vec![creature_affordance(foe, 6_000, true, true)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(vec![EquippedView {
            slot: 3,
            item: arm_item(),
        }]),
        QueryResult::Journal(Vec::new()),
    ];
    (rig, foe, q)
}

fn used_item_on(dec: &Decision, foe: EntityId) -> bool {
    dec.commands.iter().any(|c| {
        matches!(c, CoreCommand::UseItem { item, target, .. }
            if *item == ARM && *target == foe)
    })
}

#[test]
fn a_worn_item_with_a_power_on_creatures_is_used_on_the_hostile_not_twice_in_a_while() {
    let (mut rig, foe, q) = arm_rig();
    // First the item is read (nothing known yet).
    let dec = rig.step(10, &[], &q);
    assert!(
        dec.queries
            .iter()
            .any(|q| matches!(q, Query::ItemOptions { item, .. } if *item == ARM)),
        "{dec:?}"
    );
    let mut known = q.clone();
    known.push(arm_options(true, ItemUseCategory::Other, None));
    let dec = rig.step(11, &[], &known);
    assert!(used_item_on(&dec, foe), "{dec:?}");
    // Not again within the interval (270 ticks), again after it.
    // What it did is seen: one that does nothing is not used again (route-v118).
    let hurt = [effect_damage(12, 20, rig.player)];
    assert!(!used_item_on(&rig.step(12, &hurt, &known), foe));
    assert!(!used_item_on(&rig.step(11 + 269, &[], &known), foe));
    assert!(used_item_on(&rig.step(11 + 270, &[], &known), foe));
}

/// (route-v108) No attack takes the place of a device's order before the
/// device has been used; once it has, the attack goes on.
#[test]
fn the_order_for_a_worn_device_stands_until_it_is_used() {
    let (mut rig, foe, q) = arm_rig();
    let mut known = q.clone();
    known.push(arm_options(true, ItemUseCategory::Other, None));
    let first = 10;
    assert!(used_item_on(&rig.step(first, &[], &known), foe));
    let attacks = |dec: &Decision| {
        dec.commands.iter().any(|c| {
            matches!(
                c,
                CoreCommand::Attack { .. } | CoreCommand::ModeAttack { .. }
            )
        })
    };
    let dec = rig.step(first + 1, &[], &known);
    assert!(dec.commands.is_empty(), "{dec:?}");
    let mut using = known.clone();
    using[0] = status_doing(
        rig.player,
        None,
        Some(CurrentActionView {
            action_id: ActionId(5),
            kind: ActionKind::Item,
            phase: ActionPhase::Executing,
            target: None,
        }),
    );
    for tick in first + 2..first + 60 {
        let dec = rig.step(tick, &[], &using);
        assert!(dec.commands.is_empty(), "{tick}: {dec:?}");
    }
    assert!((first + 60..first + 120).any(|t| attacks(&rig.step(t, &[], &known))));
}

#[test]
fn a_worn_item_that_heals_aims_at_the_user_or_is_empty_is_not_used_on_a_foe() {
    for (creature, category, charges) in [
        (true, ItemUseCategory::HealingItem, None),
        (false, ItemUseCategory::Other, None),
        (true, ItemUseCategory::Other, Some(0)),
    ] {
        let (mut rig, foe, q) = arm_rig();
        let mut known = q.clone();
        known.push(arm_options(creature, category, charges));
        for tick in 10..14 {
            let dec = rig.step(tick, &[], &known);
            assert!(!used_item_on(&dec, foe), "{category:?} {creature}: {dec:?}");
        }
    }
}

/// (route-v72) A worn energy shield goes on the leader itself, against a tough
/// foe only, and not again for 30 seconds.
#[test]
fn a_worn_item_for_its_user_only_is_used_on_the_leader_in_a_tough_fight() {
    for (hp, expected) in [(60, true), (8, false)] {
        let (mut rig, foe, q) = arm_rig();
        let mut known = q.clone();
        known.push(arm_options(false, ItemUseCategory::Other, None));
        let mut foe_status = status(foe, None);
        if let QueryResult::CharacterStatus(Some(s)) = &mut foe_status {
            s.max_hp = hp;
        }
        known.push(foe_status);
        let me = rig.player;
        let raised: Vec<u64> = (10..3_700)
            .filter(|t| used_item_on(&rig.step(*t, &[], &known), me))
            .collect();
        if expected {
            assert!(raised.len() >= 2, "{raised:?}");
            assert!(
                raised.windows(2).all(|w| w[1] - w[0] >= 1_800),
                "{raised:?}"
            );
        } else {
            assert!(raised.is_empty(), "{raised:?}");
        }
    }
}

/// (route-v176) Hit by a foe the plan runs past, the leader raises the worn
/// shield, though that is no fight.
#[test]
fn a_run_past_spared_foes_raises_the_shield_when_hit() {
    let raised = |hit: bool, word: &str| {
        let (mut rig, foe, q) = arm_rig();
        rig.policy = RoutePolicy::new("m_d").with_goals(
            cotoroid_playtest::goals::GoalPlan::parse(&format!(
                "main a journal:syn_q>=10{word}\nmain b gameend\n"
            ))
            .expect("a plan"),
        );
        rig.module.entities.retain(|e| e.id != foe);
        tagged_creature(&mut rig, foe, "syn_droid");
        for e in &mut rig.snapshot.entities {
            e.in_combat = false;
        }
        let mut known = q.clone();
        known.push(arm_options(false, ItemUseCategory::Other, None));
        let me = rig.player;
        let mut shot = effect_damage(10, 5, foe);
        if let CoreEvent::Damaged { target, .. } = &mut shot {
            *target = me;
        }
        let events = if hit { vec![shot] } else { Vec::new() };
        let mut used = used_item_on(&rig.step(10, &events, &known), me);
        for t in 11..20 {
            used |= used_item_on(&rig.step(t, &[], &known), me);
        }
        used
    };
    assert!(raised(true, " @spare:syn_droid"));
    assert!(!raised(false, " @spare:syn_droid"));
    assert!(!raised(true, ""));
}

/// (route-v181) A foe that did most of the damage and is slow to fell, and one
/// that falls in half the rounds: the leader stays with one of them.
#[test]
fn two_target_rules_do_not_pass_the_leader_to_and_fro() {
    let mut rig = Rig::new();
    rig.snapshot.entities[0].in_combat = true;
    let foes: Vec<EntityId> = (10..14).map(|i| EntityId::new(i, 0)).collect();
    let mut affordances = Vec::new();
    for (i, id) in foes.iter().enumerate() {
        rig.add(*id, EntityKind::Creature, None);
        affordances.push(creature_affordance(*id, 1_500 + i as u64 * 500, true, true));
    }
    let mut q = results(rig.player, affordances);
    for (i, id) in foes.iter().enumerate() {
        let hp = if i == 0 { 260 } else { 80 };
        q.push(hurt_status(*id, hp, hp));
        q.push(preview(rig.player, *id, None, 60, 2));
    }
    rig.step(10, &[], &q);
    rig.step(11, &[hurt_by(11, rig.player, Some(foes[0]), 200)], &q);
    let mut fought = Vec::new();
    for t in 12..200 {
        for c in &rig.step(t, &[], &q).commands {
            if let CoreCommand::Attack { target, .. } | CoreCommand::ModeAttack { target, .. } = c
                && fought.last() != Some(target)
            {
                fought.push(*target);
            }
        }
    }
    assert!(fought.len() <= 2, "{fought:?}");
}

/// (route-v181) A leader with other things on its arms puts a shield from the
/// pack on when it is hurt in a tough fight; unhurt, it does not.
#[test]
fn a_hurt_leader_puts_a_shield_on_from_the_pack() {
    const SHIELD: ItemId = ItemId(77);
    let puts_on = |hp: i32| {
        let (mut rig, foe, mut q) = arm_rig();
        q[0] = hurt_status(rig.player, hp, 100);
        q[2] = QueryResult::Inventory(vec![pack_item(SHIELD.0, &[7, 8])]);
        q.push(arm_options(true, ItemUseCategory::HealingItem, None));
        q.push(hurt_status(foe, 200, 200));
        let mut shield = arm_options(false, ItemUseCategory::Other, Some(1));
        if let QueryResult::ItemOptions(Some(o)) = &mut shield {
            o.item = SHIELD;
            o.equipment = vec![EquipmentSlotOption {
                slot: 7,
                legal: true,
                comparison: None,
            }];
        }
        let mut asked = false;
        (10..40).any(|t| {
            let mut now = q.clone();
            if asked {
                now.push(shield.clone());
            }
            let dec = rig.step(t, &[], &now);
            asked |= dec
                .queries
                .iter()
                .any(|q| matches!(q, Query::ItemOptions { item, .. } if *item == SHIELD));
            dec.commands
                .iter()
                .any(|c| matches!(c, CoreCommand::Equip { item, slot: 7, .. } if *item == SHIELD))
                && dec.reasons[0].code == "shield_from_pack"
        })
    };
    assert!(puts_on(50));
    assert!(!puts_on(90));
}

/// (route-v94) A shield that is used up is raised again at once.
#[test]
fn a_used_up_shield_is_raised_again_at_once() {
    let (mut rig, foe, q) = arm_rig();
    let mut known = q.clone();
    known.push(arm_options(false, ItemUseCategory::Other, None));
    let mut foe_status = status(foe, None);
    if let QueryResult::CharacterStatus(Some(s)) = &mut foe_status {
        s.max_hp = 60;
    }
    known.push(foe_status);
    let me = rig.player;
    let first = (10..40)
        .find(|t| used_item_on(&rig.step(*t, &[], &known), me))
        .expect("the shield is raised");
    assert!(!used_item_on(&rig.step(first + 50, &[], &known), me));
    let gone = [CoreEvent::EffectRemoved {
        tick: Tick(first + 60),
        target: me,
        effect: 1,
        kind: cotoroid_protocol::EffectKind::ForceShield,
        reason: cotoroid_protocol::EffectEnd::Depleted,
    }];
    assert!(used_item_on(&rig.step(first + 60, &gone, &known), me));
}

/// (route-v94) A device is not used again on a foe that proved immune to it.
#[test]
fn a_device_is_not_used_again_on_an_immune_foe() {
    for immune in [true, false] {
        let (mut rig, foe, q) = arm_rig();
        let mut known = q.clone();
        known.push(arm_options(true, ItemUseCategory::Other, None));
        let first = (10..40)
            .find(|t| used_item_on(&rig.step(*t, &[], &known), foe))
            .expect("the device is used");
        let saved = [CoreEvent::SavingThrowRolled {
            tick: Tick(first + 76),
            creature: foe,
            save: cotoroid_protocol::SaveKind::Will,
            dc: 15,
            save_type: 10,
            roll: None,
            bonus: 0,
            modifiers: Vec::new(),
            result: if immune {
                cotoroid_protocol::SaveResult::Immune
            } else {
                cotoroid_protocol::SaveResult::Failed
            },
        }];
        rig.step(first + 76, &saved, &known);
        let hurt = [effect_damage(first + 77, 20, rig.player)];
        rig.step(first + 77, &hurt, &known);
        let again =
            (first + 270..first + 600).any(|t| used_item_on(&rig.step(t, &[], &known), foe));
        assert_eq!(again, !immune);
    }
}

/// (route-v94) No grenade is ordered while the one before is being thrown.
#[test]
fn a_throw_under_way_is_not_cut_short() {
    let (mut rig, mut q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 1000)], true);
    assert!(thrown_at(&rig.step(10, &[], &q)).is_some());
    let idle = std::mem::replace(
        &mut q[0],
        status_doing(
            rig.player,
            None,
            Some(CurrentActionView {
                action_id: ActionId(5),
                kind: ActionKind::Item,
                phase: ActionPhase::Executing,
                target: None,
            }),
        ),
    );
    let hurt = [effect_damage(150, 12, rig.player)];
    assert_eq!(thrown_at(&rig.step(150, &hurt, &q)), None);
    q[0] = idle;
    assert!(thrown_at(&rig.step(200, &[], &q)).is_some());
}

/// (route-v94) Each grenade is tried once on a kind of foe; then the one that
/// hurt it most is thrown.
#[test]
fn the_grenade_that_hurt_most_is_thrown_again() {
    const OTHER: ItemId = ItemId(301);
    let (mut rig, mut q) = grenade_rig(&[(8, 10000, 0), (9, 11000, 1000)], true);
    let mut more = Vec::new();
    for r in &q {
        match r {
            QueryResult::ItemOptions(Some(o)) => {
                let mut o = o.clone();
                o.item = OTHER;
                o.activation_power = Some(91);
                more.push(QueryResult::ItemOptions(Some(o)));
            }
            QueryResult::Inventory(items) => {
                let mut items = items.clone();
                let mut other = items[0].clone();
                other.item = OTHER;
                items.push(other);
                more.push(QueryResult::Inventory(items));
            }
            r => more.push(r.clone()),
        }
    }
    more.push(grenade_pack(true).remove(1));
    q = more;
    let thrown = |dec: &Decision| {
        dec.commands.iter().find_map(|c| match c {
            CoreCommand::UseItemAt { item, .. } => Some(*item),
            _ => None,
        })
    };
    let hurt = |tick: u64, amount: i32, source: EntityId| {
        [CoreEvent::Damaged {
            tick: Tick(tick),
            target: EntityId::new(8, 0),
            source: Some(source),
            cause: cotoroid_protocol::DamageCause::Effect,
            amount,
            damage_type: 1,
            applied: amount,
            prevented: None,
            hit_points: 50,
        }]
    };
    let me = rig.player;
    assert_eq!(thrown(&rig.step(10, &[], &q)), Some(GRENADE));
    rig.step(80, &hurt(80, 10, me), &q);
    assert_eq!(thrown(&rig.step(200, &[], &q)), Some(OTHER));
    rig.step(270, &hurt(270, 22, me), &q);
    assert_eq!(thrown(&rig.step(400, &[], &q)), Some(OTHER));
}

/// (route-v88) A leader who fights a tough foe alone takes a stim from the
/// pack, once; with a companion at their side it is kept, unless (route-v103)
/// the foes are strong.
#[test]
fn a_leader_who_fights_alone_takes_a_stim() {
    for (alone, foe_hp, expected) in [(true, 60, 1), (false, 60, 0), (false, 400, 1)] {
        let (mut rig, foe, mut q) = arm_rig();
        q[2] = QueryResult::Inventory(vec![ItemView {
            usable: true,
            ..arm_item()
        }]);
        q[3] = QueryResult::Equipment(Vec::new());
        // A stim can be given to anyone friendly, oneself included.
        let mut stim = arm_options(true, ItemUseCategory::Other, None);
        if let QueryResult::ItemOptions(Some(o)) = &mut stim {
            o.legal_target_kinds.self_target = true;
        }
        q.push(stim);
        let mut foe_status = status(foe, None);
        if let QueryResult::CharacterStatus(Some(s)) = &mut foe_status {
            s.max_hp = foe_hp;
        }
        q.push(foe_status);
        if !alone {
            let member = EntityId::new(9, 0);
            rig.add(member, EntityKind::Creature, None);
            rig.snapshot.control.party.push(member);
        }
        let me = rig.player;
        let taken = (10..600)
            .filter(|t| used_item_on(&rig.step(*t, &[], &q), me))
            .count();
        assert_eq!(taken, expected);
    }
}

/// (route-v120) One stim at a time: the next waits until the one before has
/// been used, so a healing item can come between.
#[test]
fn stims_are_taken_one_at_a_time() {
    const OTHER: ItemId = ItemId(78);
    let (mut rig, foe, mut q) = arm_rig();
    let first = ItemView {
        usable: true,
        ..arm_item()
    };
    let second = ItemView {
        item: OTHER,
        tag: "other_stim".to_string(),
        ..first.clone()
    };
    let first_id = first.item;
    q[2] = QueryResult::Inventory(vec![first, second]);
    q[3] = QueryResult::Equipment(Vec::new());
    for id in [first_id, OTHER] {
        let mut stim = arm_options(true, ItemUseCategory::Other, None);
        if let QueryResult::ItemOptions(Some(o)) = &mut stim {
            o.item = id;
            o.legal_target_kinds.self_target = true;
        }
        q.push(stim);
    }
    q.push(hurt_status(foe, 60, 60));
    let stim = |d: &Decision| d.reasons.iter().any(|r| r.code == "stim_alone");
    let taken: Vec<u64> = (10..1_000)
        .filter(|t| stim(&rig.step(*t, &[], &q)))
        .collect();
    assert_eq!(taken.len(), 2, "{taken:?}");
    assert!(taken[1] >= taken[0] + 100, "{taken:?}");
}

#[test]
fn a_worn_item_power_is_not_used_when_no_fight_is_on() {
    let (mut rig, foe, q) = arm_rig();
    rig.snapshot.entities[0].in_combat = false;
    let mut known = q.clone();
    known.push(arm_options(true, ItemUseCategory::Other, None));
    for tick in 10..14 {
        assert!(!used_item_on(&rig.step(tick, &[], &known), foe));
    }
}

// ---- a container with no path waits for the signature to change ----

#[test]
fn a_container_with_no_path_waits_for_the_progress_signature_to_change() {
    let mut rig = Rig::new();
    let chest = EntityId::new(17, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    let q = results(rig.player, vec![chest_affordance(chest)]);
    assert_eq!(rig.step(10, &[], &q).reasons[0].code, "open_container");
    let failed = [CoreEvent::InteractionFailed {
        tick: Tick(19),
        action: ActionId(2),
        actor: rig.player,
        target: chest,
        reason: cotoroid_protocol::InteractionFailure::Unreachable,
    }];
    assert_ne!(rig.step(20, &failed, &q).reasons[0].code, "open_container");
    // An event that bumps the world epoch without touching the signature (a
    // lock somewhere changes) does not bring the chest back.
    let lock = [CoreEvent::LockChanged {
        tick: Tick(29),
        entity: EntityId::new(31, 0),
        locked: false,
        by: None,
    }];
    for tick in [30, 40, 50] {
        let ev: &[CoreEvent] = if tick == 30 { &lock } else { &[] };
        let dec = rig.step(tick, ev, &q);
        assert_ne!(dec.reasons[0].code, "open_container", "tick {tick}");
    }
    // A door opens: the signature changes and the chest is tried again.
    let door = EntityId::new(32, 0);
    rig.add(door, EntityKind::Door, Some(true));
    let opened = [CoreEvent::OpenStateChanged {
        tick: Tick(59),
        entity: door,
        open: true,
        by: None,
    }];
    let dec = rig.step(60, &opened, &q);
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
}

// ---- the loop breaker: a module entered three times with no plot change ----

/// The leader in `m_b` with two near doors: `onward` leads on toward the
/// destination through `m_c`, `side` leads to `m_x`, which reaches nothing.
/// The bot has entered `m_c` `entries` times, each visit with a death in it
/// (not a plot change, and not an idle visit either), and stands in `m_b`.
fn loop_rig(entries: u32) -> (Decision, EntityId, EntityId) {
    let (mut rig, onward, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            far_door_affordance(onward, false),
            far_door_affordance(side, false),
        ],
    );
    let mut tick = 1;
    rig.step(tick, &[], &q);
    for n in 0..entries {
        rig.module.module = "m_c".to_string();
        tick += 1;
        rig.step(tick, &[], &q);
        tick += 1;
        rig.step(tick, &[died(tick, EntityId::new(90 + n, 0))], &q);
        rig.module.module = "m_b".to_string();
        tick += 1;
        rig.step(tick, &[], &q);
        tick += 1;
    }
    let dec = rig.step(tick, &[], &q);
    (dec, onward, side)
}

#[test]
fn a_door_into_a_module_entered_three_times_with_no_plot_change_goes_last() {
    // Control: two visits are not a loop, the way on is still first.
    let (dec, onward, _) = loop_rig(2);
    assert!(interacts_with(&dec, onward), "{dec:?}");
    // The third entry spends the door: the untried one is taken first.
    let (dec, onward, side) = loop_rig(3);
    assert!(interacts_with(&dec, side), "{dec:?}");
    assert!(!interacts_with(&dec, onward), "{dec:?}");
}

#[test]
fn a_plot_change_gives_a_looped_door_back() {
    let (mut rig, onward, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            far_door_affordance(onward, false),
            far_door_affordance(side, false),
        ],
    );
    let mut tick = 1;
    rig.step(tick, &[], &q);
    for n in 0..3 {
        rig.module.module = "m_c".to_string();
        tick += 1;
        rig.step(tick, &[died(tick, EntityId::new(90 + n, 0))], &q);
        rig.module.module = "m_b".to_string();
        tick += 1;
        rig.step(tick, &[], &q);
        tick += 1;
    }
    // A journal entry changes the plot mark: the count starts over.
    let journal = QueryResult::Journal(vec![cotoroid_protocol::JournalEntryView {
        tag: "syn_quest".to_string(),
        state: 10,
    }]);
    let mut changed = q.clone();
    for r in &mut changed {
        if matches!(r, QueryResult::Journal(_)) {
            *r = journal.clone();
        }
    }
    let dec = rig.step(tick, &[], &changed);
    assert!(interacts_with(&dec, onward), "{dec:?}");
}

// ---- the object whose script opens a spent locked door ----

fn terminal_affordance(target: EntityId) -> Affordance {
    Affordance {
        target,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::Use),
        distance_mm: 60_000,
        in_range: false,
        line_of_sight: Some(false),
        hostile: None,
        open: None,
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    }
}

/// `two_door_rig` plus a terminal in `m_b` whose conversation runs a script
/// that opens the locked onward door. The terminal stands farther from the
/// leader than the side door and has no graph distance to the destination.
fn opener_rig(with_opens_edge: bool) -> (Rig, EntityId, EntityId, EntityId) {
    let (mut rig, locked, side) = two_door_rig();
    let terminal = EntityId::new(12, 0);
    let node = rig.graph.node(NodeKind::Object, "obj:m_b/placeable#2");
    rig.graph.set_attr(node, "kind", "placeable");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    rig.graph.edge(m_b, EdgeKind::Contains, node, "");
    let dlg = rig
        .graph
        .node(NodeKind::DialogueNode, "dlg:syn_terminal#e0");
    let script = rig.graph.node(NodeKind::Script, "script:syn_open_door");
    rig.graph.edge(node, EdgeKind::StartsDialogue, dlg, "");
    rig.graph.edge(dlg, EdgeKind::RunsScript, script, "action");
    if with_opens_edge {
        let door = rig.graph.node(NodeKind::Object, "obj:m_b/door#0");
        rig.graph.edge(script, EdgeKind::Opens, door, "");
    }
    let mut descriptor = door_descriptor(terminal, 2);
    descriptor.kind = EntityKind::Placeable;
    rig.module.entities.push(descriptor);
    rig.add(terminal, EntityKind::Placeable, None);
    for e in &mut rig.snapshot.entities {
        if e.id == terminal {
            e.position = Position::new(50_000, 0, 0);
        } else if e.id == side {
            e.position = Position::new(10_000, 0, 0);
        }
    }
    (rig, locked, side, terminal)
}

/// Runs the bot at the locked door until it gives the door up; the first
/// entity it then goes to (the side door or the terminal) is returned.
fn first_goal_after_the_lock(with_opens_edge: bool) -> (EntityId, EntityId, EntityId) {
    let (mut rig, locked, side, terminal) = opener_rig(with_opens_edge);
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
        ],
    );
    let first = rig.step(10, &[], &q);
    assert!(interacts_with(&first, locked), "{first:?}");
    for tick in 11..60 {
        let dec = rig.step(tick, &[], &q);
        for who in [side, terminal] {
            if interacts_with(&dec, who) {
                return (who, side, terminal);
            }
        }
    }
    panic!("neither the side door nor the terminal is ever tried");
}

#[test]
fn what_opens_a_spent_locked_door_by_script_is_gone_to_before_other_goals() {
    let (first, _, terminal) = first_goal_after_the_lock(true);
    assert_eq!(first, terminal, "the terminal that opens the door");
}

#[test]
fn an_object_that_does_not_open_the_door_gets_no_such_priority() {
    // Control: the same terminal with no Opens edge; the nearer side door goes first.
    let (first, side, _) = first_goal_after_the_lock(false);
    assert_eq!(first, side);
}

// ---- route-v52: transition triggers, the walk, world damage, opener clicks ----

/// `m_b` of the module chain with a transition trigger (square 0..1000 mm, its
/// stand point is (500, 500)) that leads on to `m_c`, toward the destination.
fn transition_trigger_rig() -> (Rig, EntityId) {
    let mut rig = chain_rig("m_b");
    let tr = rig
        .graph
        .node(NodeKind::Transition, "transition:m_b/trigger#0");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let m_c = rig.graph.node(NodeKind::Module, "module:m_c");
    rig.graph.edge(m_b, EdgeKind::Contains, tr, "");
    rig.graph.edge(tr, EdgeKind::Leads, m_c, "");
    let trigger = EntityId::new(40, 0);
    rig.module.entities.push(EntityDescriptor {
        id: trigger,
        kind: EntityKind::Trigger,
        tag: Some("syn_exit".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: Some(0),
        sound_audio: None,
    });
    rig.add(trigger, EntityKind::Trigger, None);
    rig.module.polygons.push(PolygonView {
        entity: trigger,
        points: vec![
            Position::new(0, 0, 0),
            Position::new(1_000, 0, 0),
            Position::new(1_000, 1_000, 0),
            Position::new(0, 1_000, 0),
        ],
    });
    // The leader stands well away from the stand point.
    rig.snapshot.entities[0].position = Position::new(20_000, 0, 0);
    (rig, trigger)
}

fn only_move(dec: &Decision) -> Option<Position> {
    match dec.commands[..] {
        [CoreCommand::MoveIntent { target, .. }] => Some(target),
        _ => None,
    }
}

#[test]
fn a_transition_trigger_toward_the_destination_is_walked_into() {
    let (mut rig, trigger) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "walk_transition_trigger", "{dec:?}");
    assert_eq!(only_move(&dec), Some(Position::new(500, 500, 0)), "{dec:?}");
    assert_eq!(dec.goal.as_ref().and_then(|g| g.entity_id), Some(trigger));
}

/// (route-v131) A walk into a transition belongs to the step of the plan it was
/// chosen for: once that step is done, the next one decides.
#[test]
fn a_transition_walk_ends_with_its_step() {
    for (state, hunts) in [(10, true), (5, false)] {
        let (mut rig, _) = transition_trigger_rig();
        let plan = cotoroid_playtest::goals::GoalPlan::parse(
            "main first journal:syn_q>=10\nmain second journal:syn_r @kill:syn_hound*\n",
        )
        .expect("a plan");
        rig.policy = RoutePolicy::new("m_c").with_goals(plan);
        let foe = EntityId::new(41, 0);
        tagged_creature(&mut rig, foe, "syn_hound01a");
        if let Some(e) = rig.snapshot.entities.iter_mut().find(|e| e.id == foe) {
            e.position = Position::new(60_000, 0, 0);
        }
        let mut seen = creature_affordance(foe, 40_000, true, true);
        seen.line_of_sight = Some(false);
        let q = results(rig.player, vec![seen]);
        let dec = rig.step(10, &[], &q);
        assert_eq!(dec.reasons[0].code, "goal_changed", "{dec:?}");
        assert!(only_move(&dec).is_some(), "{dec:?}");
        if let Some(e) = rig.snapshot.entities.first_mut() {
            e.target = Some(Position::new(500, 500, 0));
        }
        let news = [CoreEvent::JournalUpdated {
            tick: Tick(11),
            quest: "syn_q".to_string(),
            state,
            previous: None,
            source: cotoroid_protocol::JournalSource::Script,
        }];
        let dec = rig.step(11, &news, &q);
        let hunt = dec.reasons.iter().any(|r| r.code == "goal_hint_kill");
        assert_eq!(hunt, hunts, "{state}: {dec:?}");
    }
}

#[test]
fn a_transition_trigger_that_leads_nowhere_is_not_a_goal() {
    let (mut rig, _) = transition_trigger_rig();
    // Re-point the transition at the dead-end module.
    let tr = rig.graph.find("transition:m_b/trigger#0").unwrap();
    let m_c = rig.graph.find("module:m_c").unwrap();
    let m_x = rig.graph.find("module:m_x").unwrap();
    rig.graph.edges.retain(|e| !(e.from == tr && e.to == m_c));
    rig.graph.edge(tr, EdgeKind::Leads, m_x, "");
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_ne!(dec.reasons[0].code, "walk_transition_trigger", "{dec:?}");
}

#[test]
fn a_transition_trigger_without_a_polygon_is_not_walked_into() {
    let (mut rig, _) = transition_trigger_rig();
    rig.module.polygons.clear();
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_ne!(dec.reasons[0].code, "walk_transition_trigger", "{dec:?}");
    assert!(only_move(&dec).is_none(), "{dec:?}");
}

#[test]
fn a_transition_trigger_is_walked_at_most_three_times_a_visit() {
    let (mut rig, _) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    let mut walks = 0;
    // The leader never gets there and never has a target: each walk is given
    // its reissues, ends, and may be started again.
    for tick in 10..400 {
        let dec = rig.step(tick, &[], &q);
        if dec
            .reasons
            .iter()
            .any(|r| r.code == "walk_transition_trigger")
        {
            walks += 1;
        }
    }
    assert_eq!(walks, 3);
}

#[test]
fn a_door_a_script_opens_brings_an_exit_given_up_back_once() {
    let (mut rig, trigger) = transition_trigger_rig();
    let door = EntityId::new(77, 0);
    let chest = EntityId::new(78, 0);
    rig.add(door, EntityKind::Door, Some(false));
    rig.add(chest, EntityKind::Placeable, Some(false));
    let q = results(rig.player, Vec::new());
    let player = rig.player;
    let opened_by =
        |entity: EntityId, tick: u64, by: Option<EntityId>| CoreEvent::OpenStateChanged {
            tick: Tick(tick),
            entity,
            open: true,
            by,
        };
    let opened = |entity: EntityId, tick: u64| opened_by(entity, tick, Some(entity));
    let mut tick = 10;
    let mut walks = |first: &[CoreEvent]| {
        let mut n = 0;
        for i in 0..200 {
            let events = if i == 0 { first } else { &[] };
            let dec = rig.step(tick, events, &q);
            if dec.reasons[0].code == "walk_transition_trigger" {
                assert_eq!(dec.goal.as_ref().and_then(|g| g.entity_id), Some(trigger));
                n += 1;
            }
            tick += 1;
        }
        n
    };
    assert_eq!(walks(&[]), 3, "given up after three walks");
    assert_eq!(walks(&[opened(chest, 210)]), 0, "a chest shuts no way");
    assert_eq!(
        walks(&[opened_by(door, 410, Some(player))]),
        0,
        "the party's own doors do not count"
    );
    assert_eq!(walks(&[opened(door, 610)]), 3, "the door had shut it");
    assert_eq!(walks(&[opened(door, 810)]), 0, "once for each door");
}

#[test]
fn the_transition_walk_holds_until_the_leader_is_at_the_stand_point() {
    let (mut rig, _) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    let first = rig.step(10, &[], &q);
    assert_eq!(first.reasons[0].code, "walk_transition_trigger");
    // Under way, the leader has a target. Even 1 m from the stand point (inside
    // the ordinary explore radius) the walk holds with no new order.
    rig.snapshot.entities[0].target = Some(Position::new(500, 500, 0));
    for (tick, x) in [(11, 20_000), (50, 5_000), (90, 1_500)] {
        rig.snapshot.entities[0].position = Position::new(x, 500, 0);
        let dec = rig.step(tick, &[], &q);
        assert_eq!(dec.reasons[0].code, "explore_walk", "x {x}: {dec:?}");
        assert!(dec.commands.is_empty(), "{dec:?}");
    }
    // Within 300 mm the walk is over.
    rig.snapshot.entities[0].position = Position::new(700, 500, 0);
    let dec = rig.step(120, &[], &q);
    assert_ne!(dec.reasons[0].code, "explore_walk", "{dec:?}");
}

#[test]
fn the_transition_walk_outranks_a_watched_doors_reclick() {
    let (mut rig, _) = transition_trigger_rig();
    // A locked door with a fail-to-open hook whose world has changed since the
    // click: normally the bot clicks it again (`door_retry`).
    let door = EntityId::new(10, 0);
    rig.module.entities.push(door_descriptor(door, 5));
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(rig.player, Vec::new());
    let first = rig.step(10, &[], &q);
    assert_eq!(
        first.reasons[0].code, "walk_transition_trigger",
        "{first:?}"
    );
    rig.snapshot.entities[0].target = Some(Position::new(500, 500, 0));
    let mut events = fail_to_open_click(11, rig.player, door, 5);
    events.push(CoreEvent::LockChanged {
        tick: Tick(12),
        entity: EntityId::new(77, 0),
        locked: false,
        by: None,
    });
    let dec = rig.step(2_000, &events, &q);
    assert_eq!(dec.reasons[0].code, "explore_walk", "{dec:?}");
    assert!(dec.commands.is_empty(), "{dec:?}");
    // Control: once the leader is there, the watched door is clicked again.
    rig.snapshot.entities[0].position = Position::new(500, 500, 0);
    rig.snapshot.entities[0].target = None;
    let dec = rig.step(2_001, &[], &q);
    assert_eq!(dec.reasons[0].code, "door_retry", "{dec:?}");
}

/// The trigger of [`transition_trigger_rig`], as no transition: its enter
/// script starts a conversation whose reply runs a script that starts the
/// next module.
fn exit_trigger_rig() -> (Rig, EntityId) {
    let (mut rig, trigger) = transition_trigger_rig();
    rig.graph = chain_rig("m_b").graph;
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let m_c = rig.graph.node(NodeKind::Module, "module:m_c");
    let obj = rig.graph.node(NodeKind::Object, "obj:m_b/trigger#0");
    rig.graph.set_attr(obj, "kind", "trigger");
    let enter = rig.graph.node(NodeKind::Script, "script:syn_enter");
    let dlg = rig.graph.node(NodeKind::Dialogue, "dlg:syn_board");
    let reply = rig.graph.node(NodeKind::DialogueNode, "dlg:syn_board#r0");
    let go = rig.graph.node(NodeKind::Script, "script:syn_go");
    rig.graph.edge(m_b, EdgeKind::Contains, obj, "");
    rig.graph
        .edge(obj, EdgeKind::RunsScript, enter, "ScriptOnEnter");
    rig.graph
        .edge(enter, EdgeKind::StartsDialogue, dlg, "script");
    rig.graph.edge(dlg, EdgeKind::Next, reply, "");
    rig.graph.edge(reply, EdgeKind::RunsScript, go, "action");
    rig.graph.edge(go, EdgeKind::StartsModule, m_c, "");
    (rig, trigger)
}

#[test]
fn a_trigger_whose_scene_starts_the_next_module_is_walked_into() {
    let (mut rig, trigger) = exit_trigger_rig();
    let q = results(rig.player, Vec::new());
    let walk = |d: &Decision| d.reasons[0].code == "walk_transition_trigger";
    // Three walks that find no way, five orders each.
    let mut tick = 10;
    let mut walks = 0;
    for _ in 0..60 {
        let dec = rig.step(tick, &[], &q);
        if walk(&dec) {
            assert_eq!(dec.goal.as_ref().and_then(|g| g.entity_id), Some(trigger));
            walks += 1;
        }
        tick += 1;
    }
    assert_eq!(walks, 3);
    // A door that opens may have shut the way: it is tried again.
    let opened = CoreEvent::OpenStateChanged {
        tick: Tick(tick),
        entity: EntityId::new(77, 0),
        open: true,
        by: None,
    };
    let dec = rig.step(tick, &[opened], &q);
    assert!(walk(&dec), "{dec:?}");
}

#[test]
fn the_transition_walk_ends_after_five_orders_that_did_not_take() {
    let (mut rig, _) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    assert_eq!(
        rig.step(10, &[], &q).reasons[0].code,
        "walk_transition_trigger"
    );
    // The leader has no target after each order: the move is given again.
    for tick in 11..=15 {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(dec.reasons[0].code, "explore_walk", "tick {tick}: {dec:?}");
        assert_eq!(only_move(&dec), Some(Position::new(500, 500, 0)));
    }
    let dec = rig.step(16, &[], &q);
    assert_ne!(dec.reasons[0].code, "explore_walk", "{dec:?}");
}

/// (route-v85) A conversation that starts on the way to the exit cuts the walk
/// short; it is no try, up to a limit.
#[test]
fn a_conversation_on_the_way_to_the_exit_is_no_failed_try() {
    let walks = |kind: DialogueKind| {
        let (mut rig, _) = transition_trigger_rig();
        let q = results(rig.player, Vec::new());
        let mut walks = 0;
        let mut talk = false;
        for tick in 10..600 {
            let events = if talk {
                vec![CoreEvent::DialogueStarted {
                    tick: Tick(tick),
                    conversation: ConversationId(tick),
                    dialogue: "syn_terminal".to_string(),
                    owner: ScriptObject::Entity(EntityId::new(90, 0)),
                    listener: Some(rig.player),
                    kind,
                    source: cotoroid_protocol::DialogueStartSource::Action {
                        caller: ScriptObject::Entity(EntityId::new(90, 0)),
                    },
                }]
            } else {
                Vec::new()
            };
            let dec = rig.step(tick, &events, &q);
            talk = dec.reasons[0].code == "walk_transition_trigger";
            walks += u32::from(talk);
        }
        walks
    };
    assert_eq!(walks(DialogueKind::Bark), 3, "a remark cuts nothing short");
    assert_eq!(walks(DialogueKind::Cinematic), 9, "six more, then no more");
}

/// (route-v85) An order that ran out of time where the leader stood was blocked
/// (the engine gives a walk up after three seconds): it is not given again.
#[test]
fn a_blocked_transition_walk_is_not_ordered_again() {
    let (mut rig, _) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    assert_eq!(
        rig.step(10, &[], &q).reasons[0].code,
        "walk_transition_trigger"
    );
    rig.snapshot.entities[0].target = Some(Position::new(500, 500, 0));
    for tick in 11..=190 {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(dec.reasons[0].code, "explore_walk", "tick {tick}: {dec:?}");
        assert!(dec.commands.is_empty(), "{dec:?}");
    }
    rig.snapshot.entities[0].target = None;
    let dec = rig.step(191, &[], &q);
    assert_ne!(dec.reasons[0].code, "explore_walk", "{dec:?}");
}

/// A leader who slid along a shut door, no nearer to the trigger, is blocked
/// too.
#[test]
fn a_walk_that_slid_along_a_door_is_not_ordered_again() {
    let (mut rig, _) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    rig.step(10, &[], &q);
    rig.snapshot.entities[0].target = Some(Position::new(500, 500, 0));
    for tick in 11..=190 {
        rig.step(tick, &[], &q);
    }
    rig.snapshot.entities[0].target = None;
    rig.snapshot.entities[0].position = Position::new(21_500, 1_500, 0);
    let dec = rig.step(191, &[], &q);
    assert_ne!(dec.reasons[0].code, "explore_walk", "{dec:?}");
}

/// Control: an order that brought the leader on is given again.
#[test]
fn a_walk_that_got_on_is_ordered_again() {
    let (mut rig, _) = transition_trigger_rig();
    let q = results(rig.player, Vec::new());
    rig.step(10, &[], &q);
    rig.snapshot.entities[0].target = Some(Position::new(500, 500, 0));
    for tick in 11..=190 {
        rig.step(tick, &[], &q);
    }
    rig.snapshot.entities[0].target = None;
    rig.snapshot.entities[0].position = Position::new(10_000, 0, 0);
    let dec = rig.step(191, &[], &q);
    assert_eq!(dec.reasons[0].code, "explore_walk", "{dec:?}");
    assert_eq!(only_move(&dec), Some(Position::new(500, 500, 0)));
}

/// A hurt leader out of a fight under `@wait:90`, as the v41 test sets it up.
fn wait_rig() -> (Rig, Vec<QueryResult>) {
    let mut rig = chain_rig("m_a");
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d")).with_goals(
        cotoroid_playtest::goals::GoalPlan::parse(
            "main a journal:syn_q>=10 @wait:90\nmain b gameend\n",
        )
        .expect("a plan"),
    );
    let q = heal_results(rig.player, 50, 100, 5);
    (rig, q)
}

fn hurt_by(tick: u64, who: EntityId, source: Option<EntityId>, applied: i32) -> CoreEvent {
    CoreEvent::Damaged {
        tick: Tick(tick),
        target: who,
        source,
        cause: DamageCause::Effect,
        amount: 3,
        damage_type: 0,
        applied,
        prevented: None,
        hit_points: 47,
    }
}

fn waits_for_regeneration(dec: &Decision) -> bool {
    dec.reasons.iter().any(|r| r.code == "rest_wait_regen")
}

#[test]
fn a_party_hurt_by_the_world_does_not_wait_for_regeneration_there_for_240_ticks() {
    let (mut rig, q) = wait_rig();
    assert!(waits_for_regeneration(&rig.step(8, &[], &q)), "control");
    let hit = [hurt_by(9, rig.player, None, 3)];
    assert!(!waits_for_regeneration(&rig.step(10, &hit, &q)));
    for tick in [100, 200, 249] {
        assert!(
            !waits_for_regeneration(&rig.step(tick, &[], &q)),
            "tick {tick}"
        );
    }
    assert!(waits_for_regeneration(&rig.step(300, &[], &q)));
}

#[test]
fn damage_from_a_creature_still_allows_the_regeneration_wait() {
    let (mut rig, q) = wait_rig();
    let foe = EntityId::new(30, 0);
    rig.add(foe, EntityKind::Creature, None);
    // A foe far away, out of the clear radius, has struck the leader.
    for e in &mut rig.snapshot.entities {
        if e.id == foe {
            e.position = Position::new(90_000, 0, 0);
        }
    }
    let hit = [hurt_by(9, rig.player, Some(foe), 3)];
    let dec = rig.step(10, &hit, &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
}

/// The wait rig with a hostile in sight at `distance_mm`.
fn wait_rig_with_foe(distance_mm: u64) -> (Rig, EntityId, Vec<QueryResult>) {
    let (mut rig, mut q) = wait_rig();
    let foe = EntityId::new(30, 0);
    rig.add(foe, EntityKind::Creature, None);
    let hostile = creature_affordance(foe, distance_mm, true, true);
    for r in &mut q {
        if let QueryResult::Affordances(list) = r {
            list.push(hostile.clone());
        }
    }
    (rig, foe, q)
}

#[test]
fn a_hurt_party_under_wait_leaves_an_idle_foe_afar_alone() {
    let (mut rig, _, q) = wait_rig_with_foe(20_000);
    let dec = rig.step(8, &[], &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
    // One within the clear radius is fought.
    let (mut rig, _, q) = wait_rig_with_foe(12_000);
    let dec = rig.step(8, &[], &q);
    assert!(!waits_for_regeneration(&dec), "{dec:?}");
    // Not one behind a wall (route-v92).
    let (mut rig, foe, mut q) = wait_rig_with_foe(12_000);
    for r in &mut q {
        if let QueryResult::Affordances(list) = r {
            for a in list.iter_mut().filter(|a| a.target == foe) {
                a.line_of_sight = Some(false);
            }
        }
    }
    let dec = rig.step(8, &[], &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
    // So is one afar that has joined the fight.
    let (mut rig, foe, q) = wait_rig_with_foe(20_000);
    for e in &mut rig.snapshot.entities {
        e.in_combat |= e.id == foe;
    }
    let dec = rig.step(8, &[], &q);
    assert!(!waits_for_regeneration(&dec), "{dec:?}");
}

#[test]
fn a_hurt_party_under_wait_searches_the_dead_first() {
    let (mut rig, mut q) = wait_rig();
    let body = EntityId::new(264, 0);
    rig.add(body, EntityKind::Creature, None);
    for r in &mut q {
        if let QueryResult::Affordances(list) = r {
            list.push(body_affordance(body, 6000, false));
        }
    }
    let dec = rig.step(8, &[], &q);
    assert!(interacts_with(&dec, body), "{dec:?}");
}

#[test]
fn a_hurt_party_under_wait_stands_through_the_combat_flag() {
    let (mut rig, q) = wait_rig();
    let player = rig.player;
    for e in &mut rig.snapshot.entities {
        e.in_combat |= e.id == player;
    }
    let dec = rig.step(8, &[], &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
}

#[test]
fn damage_that_did_nothing_does_not_stop_the_regeneration_wait() {
    let (mut rig, q) = wait_rig();
    let hit = [hurt_by(9, rig.player, None, 0)];
    let dec = rig.step(10, &hit, &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
}

#[test]
fn a_locked_door_clicked_twice_in_vain_sends_the_bot_to_what_opens_it() {
    let (mut rig, locked, side, terminal) = opener_rig(true);
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
        ],
    );
    // A click that said no, once: the locked door is still the goal.
    let one = fail_to_open_click(9, rig.player, locked, 5);
    let dec = rig.step(10, &one, &q);
    assert!(!interacts_with(&dec, terminal), "{dec:?}");
    // The second click: the terminal that opens the door by script comes first.
    let two = fail_to_open_click(19, rig.player, locked, 5);
    let dec = rig.step(20, &two, &q);
    assert!(interacts_with(&dec, terminal), "{dec:?}");
}

#[test]
fn clicks_in_vain_promote_only_what_opens_the_door() {
    // Control: the terminal has no Opens edge, so the clicks promote nothing.
    let (mut rig, locked, side, terminal) = opener_rig(false);
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
        ],
    );
    for (tick, n) in [(9, 1u64), (19, 2)] {
        let ev = fail_to_open_click(tick, rig.player, locked, 5);
        let dec = rig.step(n * 10, &ev, &q);
        assert!(!interacts_with(&dec, terminal), "{dec:?}");
    }
}

// ---- route-v54: bursts give a target up on the third cut, talks held again ---------

#[test]
fn a_target_cut_short_by_a_burst_step_is_given_up_only_on_the_third_time() {
    let (mut rig, _, q) = mine_rig(i64::from(MINE_REACH) + 2_000, "syn_mine", MINE_REACH);
    let console = EntityId::new(30, 0);
    // The first step enters the module, which drops any walk in hand.
    let _ = rig.step(10, &[], &q);
    for (round, tick) in [20u64, 30, 40].into_iter().enumerate() {
        rig.policy.set_active_intent_for_tests(console);
        let dec = rig.step(tick, &[], &q);
        assert_eq!(dec.reasons[0].code, "keep_clear_of_burst", "{dec:?}");
        assert_eq!(
            rig.policy.marked_unreachable(console),
            round == 2,
            "after interruption {}",
            round + 1
        );
    }
}

/// A conversation `test_gate` whose reply 1 writes a global its entry reads.
fn gate_graph() -> PlotGraph {
    let mut graph = PlotGraph::new("test");
    let e0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    let r0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    let r1 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r1");
    let cond = graph.node(NodeKind::Script, "script:syn_cond");
    let write = graph.node(NodeKind::Script, "script:syn_write");
    let global = graph.node(NodeKind::Global, "global:syn_gate");
    graph.edge(e0, EdgeKind::Next, r0, "");
    graph.edge(e0, EdgeKind::Next, r1, "");
    graph.edge(e0, EdgeKind::RunsScript, cond, "condition");
    graph.edge(cond, EdgeKind::ReadsGlobal, global, "");
    graph.edge(r1, EdgeKind::RunsScript, write, "action");
    graph.edge(write, EdgeKind::WritesGlobal, global, "");
    graph
}

/// One whole conversation with the only reply `reply`, then its end: the
/// decision of the step that sees the end.
fn talk_once(rig: &mut Rig, npc: EntityId, reply: u32, tick: u64) -> Decision {
    rig.snapshot = menu_snapshot(rig.player, npc, &[reply]);
    let dec = rig.step(tick, &[], &menu_identity());
    assert_eq!(dec.reasons[0].code, "select_dialogue_reply", "{dec:?}");
    rig.snapshot = snapshot_of(rig.player);
    rig.add(npc, EntityKind::Creature, None);
    let q = results(rig.player, vec![talk_affordance(npc)]);
    rig.step(tick + 10, &[ended(tick + 9)], &q)
}

#[test]
fn a_reply_that_writes_a_gate_global_holds_the_speaker_again_even_if_written_before() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.graph = gate_graph();
    // The first talk writes the gate for the first time; the second writes it
    // again. Both hold the speaker: the next step talks to it.
    let first = talk_once(&mut rig, npc, 1, 10);
    assert_eq!(first.reasons[0].code, "talk_npc", "{:?}", first.reasons);
    let second = talk_once(&mut rig, npc, 1, 100);
    assert_eq!(second.reasons[0].code, "talk_npc", "{:?}", second.reasons);
}

#[test]
fn a_conversation_that_wrote_nothing_and_left_no_untried_reply_is_not_held_again() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.graph = gate_graph();
    // Reply 0 writes nothing and is the only one offered.
    let dec = talk_once(&mut rig, npc, 0, 10);
    assert!(
        dec.reasons.iter().all(|r| r.code != "talk_npc"),
        "{:?}",
        dec.reasons
    );
}

// ---- route-v55: unlocked replies, a console held again ------------------------------

/// `gate_graph` with reply 2 behind a condition that reads the gate global,
/// and reply 0 leading on to entry 3 (so reply 0 keeps the talk going and
/// reply 2 ends it).
fn unlocked_reply_graph() -> PlotGraph {
    let mut graph = gate_graph();
    let e0 = graph.find("dlg:test_menu#e0").expect("test value");
    let r0 = graph.find("dlg:test_menu#r0").expect("test value");
    let r2 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r2");
    let e3 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e3");
    let cond = graph.find("script:syn_cond").expect("test value");
    graph.edge(e0, EdgeKind::Next, r2, "if syn_cond");
    graph.edge(r0, EdgeKind::Next, e3, "");
    // The conditioned link's own condition edge, named as the content does.
    graph.edge(e0, EdgeKind::RunsScript, cond, "condition");
    graph
}

/// The reply picked from a menu offering plain reply 0 and gated reply 2,
/// after the bot did (or did not) first choose reply 1, which writes the gate.
fn pick_between_plain_and_gated(wrote_first: bool) -> Option<u32> {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.graph = unlocked_reply_graph();
    if wrote_first {
        let first = talk_once(&mut rig, npc, 1, 10);
        assert_eq!(first.reasons[0].code, "talk_npc", "{:?}", first.reasons);
    }
    rig.snapshot = menu_snapshot(rig.player, npc, &[0, 2]);
    let dec = rig.step(100, &[], &menu_identity());
    assert_eq!(dec.reasons[0].code, "select_dialogue_reply", "{dec:?}");
    chosen_reply(&dec)
}

#[test]
fn a_gated_reply_whose_condition_reads_a_global_the_bot_wrote_is_picked_first() {
    // Offered positions: 0 is reply 0 (plain), 1 is reply 2 (gated).
    assert_eq!(pick_between_plain_and_gated(true), Some(1));
}

#[test]
fn without_the_earlier_write_the_plain_reply_that_goes_on_comes_first() {
    assert_eq!(pick_between_plain_and_gated(false), Some(0));
}

/// A panel in `m_b` the leader uses once; its conversation then runs.
fn retalk_panel_rig() -> (Rig, EntityId, Vec<QueryResult>) {
    let mut rig = chain_rig("m_b");
    let m_b = rig.graph.find("module:m_b").expect("test value");
    let panel_node = rig.graph.node(NodeKind::Object, "obj:m_b/placeable#5");
    rig.graph.set_attr(panel_node, "kind", "placeable");
    rig.graph.edge(m_b, EdgeKind::Contains, panel_node, "");
    // The gate nodes of `gate_graph` and the conversation's replies.
    let e0 = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    let r0 = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    let r1 = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#r1");
    let cond = rig.graph.node(NodeKind::Script, "script:syn_cond");
    let write = rig.graph.node(NodeKind::Script, "script:syn_write");
    let global = rig.graph.node(NodeKind::Global, "global:syn_gate");
    rig.graph.edge(e0, EdgeKind::Next, r0, "");
    rig.graph.edge(e0, EdgeKind::Next, r1, "");
    rig.graph.edge(e0, EdgeKind::RunsScript, cond, "condition");
    rig.graph.edge(cond, EdgeKind::ReadsGlobal, global, "");
    rig.graph.edge(r1, EdgeKind::RunsScript, write, "action");
    rig.graph.edge(write, EdgeKind::WritesGlobal, global, "");
    let panel = EntityId::new(20, 0);
    let mut desc = door_descriptor(panel, 5);
    desc.kind = EntityKind::Placeable;
    rig.module.entities.push(desc);
    rig.add(panel, EntityKind::Placeable, None);
    let aff = Affordance {
        target: panel,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::Use),
        distance_mm: 900,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: None,
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };
    let q = results(rig.player, vec![aff]);
    (rig, panel, q)
}

/// Uses the panel, runs its conversation choosing `reply`, ends it; returns
/// whether the next steps use the panel again.
fn panel_used_again_after(reply: u32) -> bool {
    let (mut rig, panel, q) = retalk_panel_rig();
    let first = rig.step(10, &[], &q);
    assert!(interacts_with(&first, panel), "{first:?}");
    // The conversation with the panel as its owner.
    let before = rig.snapshot.clone();
    rig.snapshot = menu_snapshot(rig.player, panel, &[reply]);
    for e in &mut rig.snapshot.entities {
        if e.id == panel {
            e.kind = EntityKind::Placeable;
        }
    }
    let dec = rig.step(20, &[], &menu_identity());
    assert_eq!(dec.reasons[0].code, "select_dialogue_reply", "{dec:?}");
    rig.snapshot = before;
    let dec = rig.step(30, &[ended(29)], &q);
    interacts_with(&dec, panel) || interacts_with(&rig.step(31, &[], &q), panel)
}

#[test]
fn a_panel_whose_conversation_wrote_a_gate_global_is_used_again_in_the_same_visit() {
    assert!(panel_used_again_after(1));
}

#[test]
fn a_panel_whose_conversation_wrote_nothing_is_not_used_again() {
    // Reply 0 writes nothing and is the only one offered: no mark, and the
    // panel was used this visit.
    assert!(!panel_used_again_after(0));
}

// ---- route-v56: hazard triggers, grenades at mines --------------------------------

/// Two trigger polygons in module `end_m01aa` (git indices 0 and 1, entities
/// 30 and 31); the graph says the first one's script damages and the
/// second's does not.
fn hazard_trigger_rig() -> (Rig, EntityId, EntityId) {
    let mut rig = Rig::new();
    rig.module.module = "end_m01aa".to_string();
    let mut graph = PlotGraph::new("test");
    let mut ids = Vec::new();
    for (i, damages) in [(0u32, true), (1, false)] {
        let obj = graph.node(NodeKind::Object, &format!("obj:end_m01aa/trigger#{i}"));
        graph.set_attr(obj, "kind", "trigger");
        let script = graph.node(NodeKind::Script, &format!("script:syn_trig_{i}"));
        if damages {
            graph.set_attr(script, "damages", "true");
        }
        graph.edge(obj, EdgeKind::RunsScript, script, "ScriptOnEnter");
        let entity = EntityId::new(30 + i, 0);
        rig.module.entities.push(EntityDescriptor {
            id: entity,
            kind: EntityKind::Trigger,
            tag: None,
            template: None,
            model: None,
            head: None,
            git_index: Some(i),
            sound_audio: None,
        });
        let x = 5_000 + i64::from(i) * 4_000;
        rig.module.polygons.push(cotoroid_protocol::PolygonView {
            entity,
            points: vec![
                Position::new(x, 0, 0),
                Position::new(x + 2_000, 0, 0),
                Position::new(x + 2_000, 2_000, 0),
                Position::new(x, 2_000, 0),
            ],
        });
        ids.push(entity);
    }
    rig.graph = graph;
    (rig, ids[0], ids[1])
}

#[test]
fn a_hazard_trigger_is_not_explored_while_a_harmless_one_is() {
    let (mut rig, hazard, harmless) = hazard_trigger_rig();
    let q = results(rig.player, Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "explore_trigger", "{dec:?}");
    assert_eq!(dec.goal.as_ref().and_then(|g| g.entity_id), Some(harmless));
    // Once the harmless one is done, the hazard is still never walked to.
    rig.snapshot.entities[0].target = None;
    rig.snapshot.entities[0].position = Position::new(10_000, 1_000, 0);
    for tick in [40, 80, 120] {
        let dec = rig.step(tick, &[], &q);
        assert_ne!(
            dec.goal.as_ref().and_then(|g| g.entity_id),
            Some(hazard),
            "{dec:?}"
        );
    }
}

fn mine_grenade_rig(x: i64) -> (Rig, Vec<QueryResult>) {
    let (rig, _, mut q) = mine_rig(x, "syn_mine", 4_000);
    q.retain(|r| !matches!(r, QueryResult::Inventory(_)));
    q.extend(grenade_pack(true));
    (rig, q)
}

#[test]
fn a_grenade_is_thrown_at_a_bursting_creature_eight_metres_off() {
    let (mut rig, q) = mine_grenade_rig(8_000);
    let dec = rig.step(10, &[], &q);
    assert_eq!(
        thrown_at(&dec),
        Some(Position::new(8_000, 0, 70)),
        "{dec:?}"
    );
    assert_eq!(dec.reasons[0].code, "throw_grenade");
    assert!(move_target(&dec).is_none(), "{dec:?}");
}

#[test]
fn a_bursting_creature_inside_its_reach_and_a_metre_gets_a_step_away_not_a_grenade() {
    let (mut rig, q) = mine_grenade_rig(4_500);
    let dec = rig.step(10, &[], &q);
    assert_eq!(thrown_at(&dec), None, "{dec:?}");
    let target = move_target(&dec).unwrap_or_else(|| panic!("no step away: {dec:?}"));
    assert!(target.x_mm < 0, "away from the creature at +x: {target:?}");
    assert_eq!(dec.reasons[0].code, "keep_clear_of_burst");
}

// ---- route-v57: a ranged weapon for creatures that burst ----------------------------

/// A mine eight metres off, the leader wielding item `in_hand`, the pack
/// holding `pack` (hand weapons), and `extra` results.
fn shoot_results(
    rig: &Rig,
    mine: EntityId,
    in_hand: u32,
    pack: &[u32],
    extra: Vec<QueryResult>,
) -> Vec<QueryResult> {
    let mut q = results(
        rig.player,
        vec![creature_affordance(mine, 8_000, true, true)],
    );
    q.retain(|r| !matches!(r, QueryResult::Inventory(_) | QueryResult::Equipment(_)));
    q.push(QueryResult::Inventory(
        pack.iter().map(|id| pack_item(*id, &[4, 5])).collect(),
    ));
    q.push(QueryResult::Equipment(vec![EquippedView {
        slot: 4,
        item: pack_item(in_hand, &[4, 5]),
    }]));
    q.extend(extra);
    q
}

/// (route-v121) By a mine the leader walks a step away to its end and lets a
/// shot under way go; only a mine about to burst cuts either short.
#[test]
fn steps_and_shots_by_a_mine_are_finished() {
    let place = |rig: &mut Rig, mine: EntityId, x: i64, walks: bool| {
        for e in &mut rig.snapshot.entities {
            if e.id == mine {
                e.position = Position::new(x, 0, 70);
            } else {
                e.target = walks.then(|| Position::new(-5_000, 0, 0));
            }
        }
    };
    let code = |d: &Decision| d.reasons[0].code.clone();
    let (mut rig, mine) = shooting_rig();
    let q = shoot_results(&rig, mine, 42, &[41], Vec::new());
    // Inside the margin: a step. Just outside again and still walking: on.
    place(&mut rig, mine, 6_400, false);
    assert_eq!(code(&rig.step(20, &[], &q)), "keep_clear_of_burst");
    place(&mut rig, mine, 6_600, true);
    let dec = rig.step(21, &[], &q);
    assert_eq!(code(&dec), "keep_clear_of_burst_moving", "{dec:?}");
    assert!(dec.commands.is_empty(), "{dec:?}");
    // The step is done: a shot.
    place(&mut rig, mine, 8_000, false);
    assert_eq!(code(&rig.step(22, &[], &q)), "shoot_burst");
    // Under way, with the mine back inside the margin: it goes on.
    let mut shooting = q.clone();
    shooting[0] = status_doing(
        rig.player,
        None,
        Some(CurrentActionView {
            action_id: ActionId(5),
            kind: ActionKind::Attack,
            phase: ActionPhase::Committed,
            target: Some(ActionTargetView::Entity(mine)),
        }),
    );
    place(&mut rig, mine, 6_400, false);
    assert_eq!(
        code(&rig.step(200, &[], &shooting)),
        "shoot_burst_committed"
    );
    // About to burst: away.
    place(&mut rig, mine, 5_000, false);
    assert_eq!(code(&rig.step(201, &[], &shooting)), "keep_clear_of_burst");
}

fn equipped_item(dec: &Decision) -> Option<ItemId> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::Equip { item, .. } => Some(*item),
        _ => None,
    })
}

fn asks_preview_of(dec: &Decision, target: EntityId) -> bool {
    dec.queries
        .iter()
        .any(|q| matches!(q, Query::AttackPreview { target: t, .. } if *t == target))
}

/// Drives the leader from a melee weapon (41) to a ranged pack weapon (42)
/// and its first shot at the mine.
fn shooting_rig() -> (Rig, EntityId) {
    let (mut rig, mine, _) = mine_rig(8_000, "syn_mine", 4_000);
    // The weapon in hand is asked about.
    let q = shoot_results(&rig, mine, 41, &[42], Vec::new());
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "shoot_burst_probe", "{dec:?}");
    assert!(asks_preview_of(&dec, mine), "{dec:?}");
    // It is melee: the pack weapon is wielded.
    let q = shoot_results(
        &rig,
        mine,
        41,
        &[42],
        vec![ranged_preview(rig.player, mine, false)],
    );
    let dec = rig.step(11, &[], &q);
    assert_eq!(dec.reasons[0].code, "wield_ranged", "{dec:?}");
    assert_eq!(equipped_item(&dec), Some(ItemId(42)));
    // In hand now: asked about, and it is ranged.
    let q = shoot_results(&rig, mine, 42, &[41], Vec::new());
    let dec = rig.step(12, &[], &q);
    assert_eq!(dec.reasons[0].code, "shoot_burst_probe", "{dec:?}");
    let q = shoot_results(
        &rig,
        mine,
        42,
        &[41],
        vec![ranged_preview(rig.player, mine, true)],
    );
    let dec = rig.step(13, &[], &q);
    assert_eq!(dec.reasons[0].code, "shoot_burst", "{dec:?}");
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Attack {
            actor: rig.player,
            target: mine,
            queue: QueueMode::Replace,
        }],
        "{dec:?}"
    );
    (rig, mine)
}

#[test]
fn a_mine_out_of_reach_is_shot_with_a_pack_weapon_the_preview_says_is_ranged() {
    shooting_rig();
}

#[test]
fn the_ranged_weapon_is_kept_while_the_mine_lives_and_put_away_after() {
    let (mut rig, mine) = shooting_rig();
    // The fight is over for the leader but the mine still floats: the gear
    // rules do not put the melee weapon back.
    rig.snapshot.entities[0].in_combat = false;
    let q = shoot_results(&rig, mine, 42, &[41], Vec::new());
    let dec = rig.step(14, &[], &q);
    assert_ne!(equipped_item(&dec), Some(ItemId(41)), "{dec:?}");
    // The mine is dead: the weapon it replaced is wielded again.
    for e in &mut rig.snapshot.entities {
        if e.id == mine {
            e.dead = true;
        }
    }
    let dec = rig.step(15, &[], &q);
    assert_eq!(dec.reasons[0].code, "unwield_ranged", "{dec:?}");
    assert_eq!(equipped_item(&dec), Some(ItemId(41)));
}

#[test]
fn with_no_ranged_weapon_the_grenade_rule_still_answers_a_mine() {
    let (mut rig, mine, _) = mine_rig(8_000, "syn_mine", 4_000);
    let mut q = shoot_results(
        &rig,
        mine,
        41,
        &[],
        vec![ranged_preview(rig.player, mine, false)],
    );
    q.retain(|r| !matches!(r, QueryResult::Inventory(_)));
    q.extend(grenade_pack(true));
    // The probe first, then the grenade once the weapon is melee and the
    // pack has no other.
    let dec = rig.step(10, &[], &q);
    let dec = if dec.reasons[0].code == "shoot_burst_probe" {
        rig.step(11, &[], &q)
    } else {
        dec
    };
    assert_eq!(dec.reasons[0].code, "throw_grenade", "{dec:?}");
}

// ---- route-v58: locks that block nothing, containers behind a shut door -----------

#[test]
fn a_lock_that_blocks_nothing_does_not_hold_the_bot_but_one_that_blocks_does() {
    use cotoroid_protocol::{CommandClass, LockKind, LockView};
    let mut rig = Rig::new();
    let chest = EntityId::new(17, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    let q = results(rig.player, vec![chest_affordance(chest)]);
    rig.snapshot.control.locks = vec![LockView {
        kind: LockKind::RestrictMode,
        blocks: Vec::new(),
    }];
    let dec = rig.step(10, &[], &q);
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
    rig.snapshot.control.locks = vec![LockView {
        kind: LockKind::NoClicks,
        blocks: vec![CommandClass::Movement, CommandClass::Interaction],
    }];
    let dec = rig.step(20, &[], &q);
    assert_eq!(
        dec.reasons[0].code, "script_control_locked",
        "{:?}",
        dec.reasons
    );
}

/// Three chests along +x behind a shut door at +3 m and a second door at -x;
/// the leader at the origin.
fn shut_door_rig() -> (Rig, [EntityId; 3], EntityId, EntityId, Vec<QueryResult>) {
    let mut rig = Rig::new();
    let chests = [
        EntityId::new(17, 0),
        EntityId::new(18, 0),
        EntityId::new(19, 0),
    ];
    let (door, behind) = (EntityId::new(31, 0), EntityId::new(32, 0));
    let mut affs = Vec::new();
    for (i, c) in chests.iter().enumerate() {
        rig.add(*c, EntityKind::Placeable, Some(false));
        let mut a = chest_affordance(*c);
        a.distance_mm = 5_000 + 1_000 * i as u64;
        affs.push(a);
    }
    rig.add(door, EntityKind::Door, Some(false));
    rig.add(behind, EntityKind::Door, Some(false));
    for e in &mut rig.snapshot.entities {
        let x = if e.id == door {
            3_000
        } else if e.id == behind {
            -2_000
        } else if let Some(i) = chests.iter().position(|c| *c == e.id) {
            5_000 + 1_000 * i as i64
        } else {
            continue;
        };
        e.position = Position::new(x, 0, 0);
    }
    for (target, distance_mm) in [(door, 3_000), (behind, 2_000)] {
        affs.push(Affordance {
            target,
            kind: EntityKind::Door,
            action: Some(DefaultAction::Open),
            distance_mm,
            in_range: false,
            line_of_sight: Some(true),
            hostile: None,
            open: Some(false),
            locked: Some(false),
            unavailable: None,
            extra: Vec::new(),
        });
    }
    let q = results(rig.player, affs);
    (rig, chests, door, behind, q)
}

fn unreachable(tick: u64, actor: EntityId, target: EntityId) -> CoreEvent {
    CoreEvent::InteractionFailed {
        tick: Tick(tick),
        action: ActionId(tick),
        actor,
        target,
        reason: cotoroid_protocol::InteractionFailure::Unreachable,
    }
}

#[test]
fn after_two_containers_prove_out_of_reach_the_shut_door_toward_them_is_tried() {
    let (mut rig, chests, door, _, q) = shut_door_rig();
    let first = rig.step(10, &[], &q);
    assert_eq!(
        first.reasons[0].code, "open_container",
        "{:?}",
        first.reasons
    );
    // One container out of reach: the next is tried (one may be a fluke).
    let dec = rig.step(20, &[unreachable(19, rig.player, chests[0])], &q);
    assert_eq!(dec.reasons[0].code, "open_container", "{:?}", dec.reasons);
    // Two: the door toward them, not the nearer one behind the leader.
    let dec = rig.step(30, &[unreachable(29, rig.player, chests[1])], &q);
    assert_eq!(dec.reasons[0].code, "door_before_loot", "{:?}", dec.reasons);
    assert_eq!(dec.goal.as_ref().and_then(|g| g.entity_id), Some(door));
    // Once only in this world state: then the looting goes on.
    rig.snapshot.entities[0].target = None;
    let dec = rig.step(40, &[], &q);
    assert_ne!(dec.reasons[0].code, "door_before_loot", "{:?}", dec.reasons);
}

/// The click on that door found it locked: the lock is dealt with before the
/// looting goes on.
#[test]
fn the_lock_of_the_shut_door_toward_the_containers_is_dealt_with() {
    let (mut rig, chests, door, _, mut q) = shut_door_rig();
    rig.step(10, &[], &q);
    rig.step(20, &[unreachable(19, rig.player, chests[0])], &q);
    let dec = rig.step(30, &[unreachable(29, rig.player, chests[1])], &q);
    assert_eq!(dec.reasons[0].code, "door_before_loot", "{:?}", dec.reasons);
    for answer in &mut q {
        if let QueryResult::Affordances(list) = answer {
            for aff in list.iter_mut().filter(|a| a.target == door) {
                aff.locked = Some(true);
            }
        }
    }
    rig.snapshot.entities[0].target = None;
    // The click reached the door: that is no way out of the rule.
    let click = CoreEvent::InteractionCompleted {
        tick: Tick(30),
        action: ActionId(30),
        actor: rig.player,
        target: door,
        act: DefaultAction::Open,
        effect: InteractEffect::Locked,
        approach_ticks: 0,
        hooks: Vec::new(),
    };
    let dec = rig.step(31, &[click], &q);
    assert!(interacts_with(&dec, door), "{dec:?}");
    assert_eq!(dec.reasons[0].code, "locked_first_interact", "{dec:?}");
}

// ---- route-v59: code locks in conversations -----------------------------------------

/// A menu: r0 ends the talk, r1 unlocks (a door script), r2 leads to entry
/// e3, whose r4 is a step of a code lock; r5 is a word that is a step.
fn lock_menu_graph() -> PlotGraph {
    let mut graph = unlock_menu_graph();
    let e3 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e3");
    let r4 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r4");
    let r5 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r5");
    let e0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    graph.edge(e3, EdgeKind::Next, r4, "");
    graph.edge(e0, EdgeKind::Next, r5, "");
    graph.set_attr(r4, "sets_checked_local", "true");
    graph.set_attr(r5, "sets_checked_local", "true");
    graph
}

fn lock_menu_pick(replies: &[u32]) -> Option<u32> {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    rig.snapshot = menu_snapshot(rig.player, npc, replies);
    rig.graph = lock_menu_graph();
    chosen_reply(&rig.step(10, &[], &menu_identity()))
}

#[test]
fn a_word_of_a_code_lock_comes_before_an_unlock_and_plain_replies() {
    // r5 (offered third) is a step of the lock.
    assert_eq!(lock_menu_pick(&[0, 1, 5]), Some(2));
}

#[test]
fn the_reply_that_leads_to_a_lock_comes_before_one_that_unlocks() {
    // r2 leads to e3 and its word r4: two links on.
    assert_eq!(lock_menu_pick(&[1, 2]), Some(1));
}

// ---- route-v60: module changes weigh more than steps ---------------------------------

/// Two ways from module `a` to `dest`: a door to `b` and a door on (two
/// module changes, few steps), or a console whose conversation runs, ten
/// lines on, a script that starts `dest` (one module change, many steps).
#[test]
fn a_route_with_fewer_module_changes_is_nearer_however_long_its_talk() {
    use cotoroid_playtest::route_policy::compute_destination_distances;
    let mut g = PlotGraph::new("test");
    let dest = g.node(NodeKind::Module, "module:dest");
    let b = g.node(NodeKind::Module, "module:b");
    let door_a = g.node(NodeKind::Transition, "transition:a/door#1");
    let door_b = g.node(NodeKind::Transition, "transition:b/door#1");
    g.edge(door_a, EdgeKind::Leads, b, "");
    g.edge(b, EdgeKind::Contains, door_b, "");
    g.edge(door_b, EdgeKind::Leads, dest, "");
    let console = g.node(NodeKind::Object, "obj:a/placeable#1");
    let mut prev = g.node(NodeKind::Dialogue, "dlg:talk@a");
    g.edge(console, EdgeKind::StartsDialogue, prev, "conversation");
    for i in 0..10 {
        let n = g.node(NodeKind::DialogueNode, &format!("dlg:talk@a#e{i}"));
        g.edge(prev, EdgeKind::Next, n, "");
        prev = n;
    }
    let jump = g.node(NodeKind::Script, "script:jump@a");
    g.edge(prev, EdgeKind::RunsScript, jump, "action");
    g.edge(jump, EdgeKind::StartsModule, dest, "");
    let d = compute_destination_distances(&g, "dest");
    assert!(
        d[&console] < d[&door_a],
        "{} vs {}",
        d[&console],
        d[&door_a]
    );
}

#[test]
fn a_condition_chain_site_is_sought_like_the_destination() {
    use cotoroid_playtest::route_policy::compute_destination_distances_without;
    use std::collections::BTreeSet;
    // Module a has a door to b, where the site stands, and a console whose
    // talk starts the destination; that talk is the failed route.
    let mut g = PlotGraph::new("test");
    let dest = g.node(NodeKind::Module, "module:dest");
    let b = g.node(NodeKind::Module, "module:b");
    let area_b = g.node(NodeKind::Area, "area:b/b");
    let site = g.node(NodeKind::Object, "obj:b/placeable#0");
    g.edge(b, EdgeKind::Contains, area_b, "");
    g.edge(area_b, EdgeKind::Contains, site, "");
    let door_a = g.node(NodeKind::Transition, "transition:a/door#1");
    g.edge(door_a, EdgeKind::Leads, b, "");
    let console = g.node(NodeKind::Object, "obj:a/placeable#1");
    let talk = g.node(NodeKind::Dialogue, "dlg:talk@a");
    g.edge(console, EdgeKind::StartsDialogue, talk, "conversation");
    let jump = g.node(NodeKind::Script, "script:jump@a");
    g.edge(talk, EdgeKind::RunsScript, jump, "end");
    g.edge(jump, EdgeKind::StartsModule, dest, "");
    let dead = BTreeSet::from([talk]);
    let without = compute_destination_distances_without(&g, "dest", &dead, &BTreeSet::new());
    assert!(!without.contains_key(&door_a), "b does not lead on");
    let sought = compute_destination_distances_without(&g, "dest", &dead, &BTreeSet::from([site]));
    assert_eq!(sought.get(&site), Some(&0));
    assert!(
        sought.contains_key(&door_a),
        "the door toward the site has a distance"
    );
}

/// (route-v65) Through the chain's door into `m_c` and straight back to
/// `m_b` with the plot as it was (a fight there is no plot): `m_c` was a dead
/// end from that door, which is a failed route until the plot moves.
#[test]
fn a_way_in_left_again_with_the_plot_unmoved_is_a_failed_route() {
    let (mut rig, onward, side) = two_door_rig();
    let both = results(
        rig.player,
        vec![
            near_door_affordance(onward, 2_000),
            near_door_affordance(side, 4_000),
        ],
    );
    let dec = rig.step(1, &[], &both);
    assert!(interacts_with(&dec, onward), "{dec:?}");
    rig.module.module = "m_c".to_string();
    // The way on from `m_c` is tried and cannot be reached (route-v66: only
    // then is the module a dead end).
    rig.step(2, &[], &results(rig.player, Vec::new()));
    rig.step(
        3,
        &[
            died(3, EntityId::new(99, 0)),
            CoreEvent::InteractionFailed {
                tick: Tick(3),
                action: cotoroid_protocol::ActionId(1),
                actor: rig.player,
                target: onward,
                reason: cotoroid_protocol::InteractionFailure::Unreachable,
            },
        ],
        &results(rig.player, Vec::new()),
    );
    rig.module.module = "m_b".to_string();
    // Unlike a visit with no known way in (see
    // `a_visit_that_changed_the_world_leaves_its_door_open`), the door is not
    // weighed by its distance either: it is no nearer than any other.
    let only_onward = results(rig.player, vec![near_door_affordance(onward, 2_000)]);
    let dec = rig.step(4, &[], &only_onward);
    let score = dec
        .candidates
        .iter()
        .find(|c| c.target == "transition:m_b/door#0")
        .map(|c| c.score);
    assert_eq!(score, Some(i64::from(u32::MAX)), "{dec:?}");
}

/// (route-v65) Reply 0 of `test_menu` is offered only to a speaker with the
/// skill of row 5 and opens something: the leader, without it, is shown
/// reply 1 alone. The talk over, the companion with ranks in it is made
/// leader and talks again.
#[test]
fn a_reply_withheld_behind_a_skill_is_asked_for_by_the_skilled_member() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    let mate = EntityId::new(3, 0);
    rig.add(mate, EntityKind::Creature, None);
    rig.snapshot.control.party.push(mate);
    let e0 = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    let r0 = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
    let r1 = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#r1");
    let check = rig.graph.node(NodeKind::Script, "script:scr_skill");
    rig.graph.set_attr(check, "reads_skills", "5");
    let open = rig.graph.node(NodeKind::Script, "script:scr_open");
    rig.graph.set_attr(open, "unlocks", "true");
    rig.graph.edge(e0, EdgeKind::Next, r0, "if scr_skill");
    rig.graph
        .edge(e0, EdgeKind::RunsScript, check, "condition link[0]");
    rig.graph.edge(e0, EdgeKind::Next, r1, "");
    rig.graph.edge(r0, EdgeKind::RunsScript, open, "action");
    rig.snapshot = menu_snapshot(rig.player, npc, &[1]);
    rig.snapshot.control.party.push(mate);
    let _ = rig.step(10, &[], &menu_identity());
    // The talk is over; the companion has ranks in skill 5.
    rig.snapshot = snapshot_of(rig.player);
    rig.snapshot.control.party.push(mate);
    rig.add(npc, EntityKind::Creature, None);
    rig.add(mate, EntityKind::Creature, None);
    let mut q = results(rig.player, vec![talk_affordance(npc)]);
    q.insert(
        1,
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: mate,
            alive: true,
            current_hp: 50,
            max_hp: 50,
            pending_level: None,
            skills: BTreeMap::from([(5, 4)]),
            current_action: None,
        })),
    );
    let dec = rig.step(20, &[ended(19)], &q);
    assert_eq!(new_leader(&dec), Some(mate), "{:?}", dec.reasons);
    // Leader now, it talks again.
    rig.snapshot.control.leader = Some(mate);
    let q = results(mate, vec![talk_affordance(npc)]);
    let dec = rig.step(21, &[], &q);
    assert_eq!(dec.reasons[0].code, "skill_talk", "{:?}", dec.reasons);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Interact {
            actor: mate,
            target: npc,
            queue: QueueMode::Replace,
        }]
    );
    // The walk over, the conversation opens a tick or two later: nothing
    // else is done meanwhile (route-v66).
    let dec = rig.step(22, &[], &q);
    assert_eq!(dec.reasons[0].code, "skill_talk_opens", "{:?}", dec.reasons);
    assert!(dec.commands.is_empty(), "{dec:?}");
}

// ---- route-v66: the way on before the way back; worn-out consoles ---------------------

/// Back from `m_c` with its own way on never tried: nothing says `m_c` is
/// a dead end, so its door keeps its route.
#[test]
fn a_module_left_with_its_way_on_untried_is_no_dead_end() {
    let (mut rig, onward, side) = two_door_rig();
    let both = results(
        rig.player,
        vec![
            near_door_affordance(onward, 2_000),
            near_door_affordance(side, 4_000),
        ],
    );
    rig.step(1, &[], &both);
    rig.module.module = "m_c".to_string();
    rig.step(2, &[], &results(rig.player, Vec::new()));
    rig.step(
        3,
        &[died(3, EntityId::new(99, 0))],
        &results(rig.player, Vec::new()),
    );
    rig.module.module = "m_b".to_string();
    let only_onward = results(rig.player, vec![near_door_affordance(onward, 2_000)]);
    let dec = rig.step(4, &[], &only_onward);
    let score = dec
        .candidates
        .iter()
        .find(|c| c.target == "transition:m_b/door#0")
        .map(|c| c.score);
    assert!(
        score.is_some_and(|s| s != i64::from(u32::MAX)),
        "{score:?} {dec:?}"
    );
}

/// Each reply ends the conversation and a new one opens: the count of the
/// visit keeps on, and the console is left once every reply is worn out.
#[test]
fn a_console_that_restarts_its_talk_is_left_once_every_reply_is_worn_out() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    let mut left_at = None;
    for talk in 1..=20_u32 {
        rig.snapshot = menu_snapshot(rig.player, npc, &[0, 1]);
        rig.snapshot.dialogue.as_mut().expect("a menu").conversation =
            ConversationId(u64::from(talk));
        let dec = rig.step(u64::from(talk) * 10, &[], &menu_identity());
        if dec.reasons[0].code == "dialogue_abort_loop" {
            left_at = Some(talk);
            break;
        }
    }
    // Two replies, six times each at least, then left.
    assert!(
        left_at.is_some_and(|t| (13..=15).contains(&t)),
        "{left_at:?}"
    );
}

/// (route-v97) Worn out or not, a conversation in which the plan has a step
/// still to take is not left.
#[test]
fn a_worn_out_console_is_not_left_while_the_plan_has_a_step_there() {
    let mut rig = hinted_menu_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @talk:syn_host @reply:test_menu:0:0\nmain third gameend\n",
    );
    let npc = EntityId::new(7, 0);
    // Played with until it is left, before the plan comes to it.
    let home = std::mem::replace(&mut rig.module.module, "m_before".to_string());
    let mut left = false;
    for talk in 1..=40_u32 {
        if talk == 21 {
            assert!(left, "the console is worn out first");
            rig.module.module.clone_from(&home);
        }
        rig.snapshot = menu_snapshot(rig.player, npc, &[0, 5]);
        rig.snapshot.dialogue.as_mut().expect("a menu").conversation =
            ConversationId(u64::from(talk));
        let mut known = menu_identity();
        for r in &mut known {
            if let QueryResult::DialogueIdentity(Some(d)) = r {
                d.conversation_id = ConversationId(u64::from(talk));
            }
        }
        rig.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
        let dec = rig.step(u64::from(talk) * 10, &[], &known);
        if talk <= 20 {
            left |= dec.reasons[0].code == "dialogue_abort_loop";
        } else {
            assert_eq!(chosen_offer(&dec), Some(0), "talk {talk}: {dec:?}");
        }
    }
}

/// A bark spoken while the leader walks to a door ends; the walk goes on and
/// is still the bot's intent: no other rule takes it over.
#[test]
fn a_walk_goes_on_through_a_bark() {
    walk_through_talk(DialogueKind::Bark);
}

/// (route-v82) So does the walk a conversation came between, while the leader
/// still carries it out.
#[test]
fn a_walk_goes_on_after_a_conversation() {
    walk_through_talk(DialogueKind::Cinematic);
}

fn walk_through_talk(kind: DialogueKind) {
    let (mut rig, onward, side) = two_door_rig();
    let both = results(
        rig.player,
        vec![
            near_door_affordance(onward, 2_000),
            near_door_affordance(side, 4_000),
        ],
    );
    let dec = rig.step(1, &[], &both);
    assert!(interacts_with(&dec, onward), "{dec:?}");
    let walking = Some(CurrentActionView {
        action_id: cotoroid_protocol::ActionId(1),
        kind: ActionKind::Interact,
        phase: cotoroid_protocol::ActionPhase::Executing,
        target: Some(cotoroid_protocol::ActionTargetView::Entity(onward)),
    });
    let mut q = both.clone();
    q[0] = status_doing(rig.player, None, walking);
    let bark = [
        CoreEvent::DialogueStarted {
            tick: Tick(2),
            conversation: ConversationId(9),
            dialogue: "d".into(),
            owner: ScriptObject::Entity(side),
            listener: Some(rig.player),
            kind,
            source: cotoroid_protocol::DialogueStartSource::Action {
                caller: ScriptObject::Entity(side),
            },
        },
        CoreEvent::DialogueEnded {
            tick: Tick(3),
            conversation: ConversationId(9),
            reason: DialogueEndReason::Finished,
        },
    ];
    let dec = rig.step(3, &bark, &q);
    assert_eq!(
        dec.reasons[0].code, "active_intent_committed",
        "{:?}",
        dec.reasons
    );
}

/// (route-v73) A bark is spoken over a fight: the bot fights on. Out of a fight
/// it hears the bark out, and a conversation holds the party anyway.
#[test]
fn a_bark_does_not_stop_a_fight() {
    for (kind, in_combat, fights) in [
        (DialogueKind::Bark, true, true),
        (DialogueKind::Bark, false, false),
        (DialogueKind::Cinematic, true, false),
    ] {
        let mut rig = Rig::new();
        let foe = EntityId::new(30, 0);
        rig.add(foe, EntityKind::Creature, None);
        rig.snapshot.dialogue = cinematic_line(rig.player, false, true).dialogue;
        rig.snapshot.dialogue.as_mut().expect("a line").kind = kind;
        let player = rig.player;
        for e in &mut rig.snapshot.entities {
            e.in_combat |= in_combat && e.id == player;
        }
        let q = results(
            rig.player,
            vec![creature_affordance(foe, 5_000, true, true)],
        );
        let dec = rig.step(10, &[], &q);
        assert_eq!(has_attack(&dec), fights, "{kind:?}: {dec:?}");
    }
}

// ---- route-v67: waiting for what was set off ------------------------------------------

/// An order given while the round on a container given up still runs waits
/// behind it; it is not sent again.
#[test]
fn an_order_waits_for_the_round_on_a_hard_object() {
    let (mut rig, onward, side) = two_door_rig();
    let doors = vec![
        near_door_affordance(onward, 2_000),
        near_door_affordance(side, 4_000),
    ];
    let hard = EntityId::new(33, 0);
    rig.add(hard, EntityKind::Placeable, Some(false));
    let mut q = results(rig.player, doors);
    q[0] = status_doing(
        rig.player,
        None,
        Some(CurrentActionView {
            action_id: cotoroid_protocol::ActionId(1),
            kind: ActionKind::Attack,
            phase: cotoroid_protocol::ActionPhase::Committed,
            target: Some(cotoroid_protocol::ActionTargetView::Entity(hard)),
        }),
    );
    let dec = rig.step(1, &[], &q);
    assert!(interacts_with(&dec, onward), "{dec:?}");
    for tick in 2..=100 {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(dec.reasons[0].code, "order_waits_for_round", "{dec:?}");
        assert!(dec.commands.is_empty(), "{dec:?}");
    }
    // Not for ever: a round that never ends does not hold the bot.
    let held = (101..=400)
        .filter(|tick| rig.step(*tick, &[], &q).commands.is_empty())
        .count();
    assert!(held < 300, "{held}");
}

/// The container the leader bashed open is done for, but the attack round
/// still runs: nothing is ordered until it ends.
#[test]
fn an_attack_round_on_a_broken_object_is_waited_out() {
    let (mut rig, onward, side) = two_door_rig();
    let doors = vec![
        near_door_affordance(onward, 2_000),
        near_door_affordance(side, 4_000),
    ];
    let broken = EntityId::new(33, 0);
    rig.add(broken, EntityKind::Placeable, Some(true));
    let mut q = results(rig.player, doors.clone());
    q[0] = status_doing(
        rig.player,
        None,
        Some(CurrentActionView {
            action_id: cotoroid_protocol::ActionId(1),
            kind: ActionKind::Attack,
            phase: cotoroid_protocol::ActionPhase::Committed,
            target: Some(cotoroid_protocol::ActionTargetView::Entity(broken)),
        }),
    );
    let dec = rig.step(1, &[], &q);
    assert_eq!(dec.reasons[0].code, "round_runs_out", "{dec:?}");
    assert!(dec.commands.is_empty());
    // (route-v74) So it is with a foe far off in the module and the combat
    // flag the blows raise.
    let foe = EntityId::new(34, 0);
    rig.add(foe, EntityKind::Creature, None);
    let player = rig.player;
    for e in &mut rig.snapshot.entities {
        e.in_combat |= e.id == player;
    }
    let mut with_foe = q.clone();
    with_foe[1] = QueryResult::Affordances(
        doors
            .iter()
            .cloned()
            .chain([creature_affordance(foe, 95_000, true, false)])
            .collect(),
    );
    let dec = rig.step(2, &[], &with_foe);
    assert_eq!(dec.reasons[0].code, "round_runs_out", "{dec:?}");
    for e in &mut rig.snapshot.entities {
        e.in_combat = false;
    }
    // The round over, the way on is taken.
    let dec = rig.step(3, &[], &results(rig.player, doors));
    assert!(interacts_with(&dec, onward), "{dec:?}");
}

/// A console just used opens its conversation a tick later: it is not used
/// again meanwhile, nor anything else done.
#[test]
fn nothing_is_ordered_right_after_an_object_was_used() {
    let (mut rig, onward, side) = two_door_rig();
    let both = results(
        rig.player,
        vec![
            near_door_affordance(onward, 2_000),
            near_door_affordance(side, 4_000),
        ],
    );
    let used = [CoreEvent::InteractionCompleted {
        tick: Tick(10),
        action: ActionId(1),
        actor: rig.player,
        target: EntityId::new(30, 0),
        act: DefaultAction::Use,
        effect: InteractEffect::Used,
        approach_ticks: 0,
        hooks: vec![ScriptHook::Used],
    }];
    let dec = rig.step(10, &used, &both);
    assert_eq!(dec.reasons[0].code, "used_settles", "{dec:?}");
    assert!(dec.commands.is_empty());
    // No conversation came: on it goes.
    let dec = rig.step(13, &[], &both);
    assert!(interacts_with(&dec, onward), "{dec:?}");
}

#[test]
fn a_scripted_jump_or_talk_start_on_the_leader_is_waited_for() {
    let walk = "walk_transition_trigger";
    for kind in [ActionKind::JumpTo, ActionKind::StartConversation] {
        let (mut rig, _) = exit_trigger_rig();
        let q = results(rig.player, Vec::new());
        let mut busy = q.clone();
        for r in &mut busy {
            if let QueryResult::CharacterStatus(Some(s)) = r {
                s.current_action = Some(CurrentActionView {
                    action_id: cotoroid_protocol::ActionId(7),
                    kind,
                    phase: cotoroid_protocol::ActionPhase::Queued,
                    target: None,
                });
            }
        }
        let dec = rig.step(10, &[], &busy);
        assert_eq!(dec.reasons[0].code, "scripted_talk_start", "{dec:?}");
        assert!(dec.commands.is_empty(), "{dec:?}");
        // Control: with nothing queued the bot goes on.
        let dec = rig.step(11, &[], &q);
        assert_eq!(dec.reasons[0].code, walk, "{dec:?}");
    }
}

// ---- route-v69: what stands in a module before the way back ---------------------------

/// `opener_rig` without the edge to the way on: the terminal opens an inner
/// door of `m_b` instead (closed, leading nowhere).
fn inner_door_rig() -> (Rig, EntityId, EntityId, EntityId) {
    let (mut rig, locked, side, terminal) = opener_rig(false);
    let inner = EntityId::new(15, 0);
    let door = rig.graph.node(NodeKind::Object, "obj:m_b/door#5");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    rig.graph.edge(m_b, EdgeKind::Contains, door, "");
    let script = rig.graph.node(NodeKind::Script, "script:syn_open_door");
    rig.graph.edge(script, EdgeKind::Opens, door, "");
    rig.module.entities.push(door_descriptor(inner, 5));
    rig.add(inner, EntityKind::Door, Some(false));
    (rig, locked, side, terminal)
}

/// A terminal that opens no door is no reason to stay: the way back first.
#[test]
fn a_placeable_that_opens_nothing_does_not_hold_the_way_back() {
    assert_eq!(first_from_the_side_door(opener_rig(false)), "side");
    assert_eq!(first_from_the_side_door(inner_door_rig()), "terminal");
}

/// (route-v85) A shut door of the module nobody tried comes before the way
/// back, however far off; once only.
#[test]
fn an_untried_shut_door_comes_before_the_way_back() {
    let (mut rig, locked, side, terminal) = opener_rig(false);
    let inner = EntityId::new(15, 0);
    rig.module.entities.push(door_descriptor(inner, 5));
    rig.add(inner, EntityKind::Door, Some(false));
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
        ],
    );
    rig.module.module = "m_x".to_string();
    let nothing = results(rig.player, Vec::new());
    let _ = rig.step(1, &[], &nothing);
    let _ = rig.step(2, &[died(2, EntityId::new(99, 0))], &nothing);
    rig.module.module = "m_b".to_string();
    let mut order = Vec::new();
    for tick in 10..90 {
        let dec = rig.step(tick, &[], &q);
        for door in [inner, side] {
            if interacts_with(&dec, door) && !order.contains(&door) {
                order.push(door);
            }
        }
    }
    assert_eq!(order, vec![inner, side]);
}

/// Into `m_b` by its side door; where the bot goes once the way on is given
/// up as locked.
fn first_from_the_side_door(rig: (Rig, EntityId, EntityId, EntityId)) -> &'static str {
    let (mut rig, locked, side, terminal) = rig;
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
        ],
    );
    rig.module.module = "m_x".to_string();
    let nothing = results(rig.player, Vec::new());
    let _ = rig.step(1, &[], &nothing);
    // Something came of that visit, so its door is not spent.
    let _ = rig.step(2, &[died(2, EntityId::new(99, 0))], &nothing);
    rig.module.module = "m_b".to_string();
    (10..90)
        .find_map(|tick| {
            let dec = rig.step(tick, &[], &q);
            if interacts_with(&dec, side) {
                Some("side")
            } else if interacts_with(&dec, terminal) {
                Some("terminal")
            } else {
                None
            }
        })
        .unwrap_or("neither")
}

/// A reply that moves the plot takes the failed mark off the way on. It was
/// still tried, so the placeables left are used before the way back.
#[test]
fn the_rest_of_the_placeables_come_first_after_the_plot_moved_too() {
    let (mut rig, locked, side, terminal) = inner_door_rig();
    let second = EntityId::new(13, 0);
    let node = rig.graph.node(NodeKind::Object, "obj:m_b/placeable#3");
    rig.graph.set_attr(node, "kind", "placeable");
    let script = rig.graph.node(NodeKind::Script, "script:syn_open_door");
    rig.graph.edge(node, EdgeKind::RunsScript, script, "OnUsed");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    rig.graph.edge(m_b, EdgeKind::Contains, node, "");
    let mut descriptor = door_descriptor(second, 3);
    descriptor.kind = EntityKind::Placeable;
    rig.module.entities.push(descriptor);
    rig.add(second, EntityKind::Placeable, None);
    for e in &mut rig.snapshot.entities {
        if e.id == second {
            e.position = Position::new(60_000, 0, 0);
        }
    }
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
            terminal_affordance(second),
        ],
    );
    rig.module.module = "m_x".to_string();
    let _ = rig.step(1, &[], &results(rig.player, Vec::new()));
    rig.module.module = "m_b".to_string();
    let mut order = Vec::new();
    for tick in 10..2_000 {
        let dec = rig.step(tick, &[], &q);
        for who in [side, terminal, second] {
            if interacts_with(&dec, who) && !order.contains(&who) {
                order.push(who);
                if who == terminal {
                    // A party of another size is a plot that moved.
                    rig.snapshot.control.party.push(EntityId::new(77, 0));
                }
            }
        }
    }
    assert_eq!(order[..2], [terminal, second], "{order:?}");
}

/// A console's three replies: two go on (and its talk opens anew after
/// them), the last leaves. Once all were chosen over and over, the last wins.
#[test]
fn a_console_that_comes_back_is_left_by_the_reply_that_leaves() {
    let mut rig = Rig::new();
    let npc = EntityId::new(7, 0);
    let mut graph = PlotGraph::new("test");
    let entry = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
    for r in [1, 2, 0] {
        let reply = graph.node(NodeKind::DialogueNode, &format!("dlg:test_menu#r{r}"));
        graph.edge(entry, EdgeKind::Next, reply, "");
        if r != 0 {
            graph.edge(reply, EdgeKind::Next, entry, "");
        }
    }
    rig.graph = graph;
    let mut picks = Vec::new();
    for talk in 1..=12_u32 {
        let tick = u64::from(talk) * 10;
        let conversation = ConversationId(u64::from(talk));
        rig.snapshot = menu_snapshot(rig.player, npc, &[1, 2, 0]);
        rig.snapshot.dialogue.as_mut().expect("a menu").conversation = conversation;
        let identity = QueryResult::DialogueIdentity(Some(DialogueIdentityView {
            resref: "test_menu".to_string(),
            entry: 0,
            conversation_id: conversation,
        }));
        let dec = rig.step(tick, &[], &[identity]);
        picks.extend(chosen_offer(&dec));
        rig.snapshot = snapshot_of(rig.player);
        let over = CoreEvent::DialogueEnded {
            tick: Tick(tick + 5),
            conversation,
            reason: DialogueEndReason::Finished,
        };
        let _ = rig.step(tick + 5, &[over], &results(rig.player, Vec::new()));
    }
    // Three times each; from then on only the one that leaves.
    assert_eq!(picks.len(), 12, "{picks:?}");
    assert!(picks[9..].iter().all(|p| *p == 2), "{picks:?}");
}

/// A bench's conversation is over and the leader walks to the next terminal
/// when the bench's screen opens: closing it does not use the terminal up.
#[test]
fn a_screen_that_opens_late_does_not_use_up_the_next_goal() {
    let (mut rig, locked, side, terminal) = opener_rig(true);
    let q = results(
        rig.player,
        vec![
            far_door_affordance(locked, true),
            far_door_affordance(side, false),
            terminal_affordance(terminal),
        ],
    );
    // What the leader finished using last is the door.
    let one = fail_to_open_click(9, rig.player, locked, 5);
    let _ = rig.step(10, &one, &q);
    let two = fail_to_open_click(19, rig.player, locked, 5);
    let dec = rig.step(20, &two, &q);
    assert!(interacts_with(&dec, terminal), "{dec:?}");
    rig.snapshot.control.context = cotoroid_protocol::PlayContext::UpgradeScreen;
    let dec = rig.step(21, &[], &[QueryResult::UpgradeScreen(None)]);
    assert_eq!(dec.reasons[0].code, "close_upgrade_screen", "{dec:?}");
    rig.snapshot.control.context = cotoroid_protocol::PlayContext::World;
    let again = (22..40).any(|tick| interacts_with(&rig.step(tick, &[], &q), terminal));
    assert!(again, "the terminal is still a goal");
}

/// Cut off from the containers, the bot stops trying them after five misses in
/// a row, and starts again once a door opens.
#[test]
fn containers_out_of_reach_one_after_another_wait_until_a_door_opens() {
    let mut rig = Rig::new();
    let chests: Vec<EntityId> = (40..52).map(|i| EntityId::new(i, 0)).collect();
    let mut affs = Vec::new();
    for c in &chests {
        rig.add(*c, EntityKind::Placeable, Some(false));
        affs.push(chest_affordance(*c));
    }
    let q = results(rig.player, affs);
    let mut tried: Vec<EntityId> = Vec::new();
    let mut tick = 10;
    while tick < 400 {
        let dec = rig.step(tick, &[], &q);
        let Some(c) = chests.iter().copied().find(|c| interacts_with(&dec, *c)) else {
            tick += 10;
            continue;
        };
        tried.push(c);
        let _ = rig.step(tick + 5, &[unreachable(tick + 5, rig.player, c)], &q);
        tick += 10;
    }
    assert_eq!(tried.len(), 5, "{tried:?}");
    let door = EntityId::new(60, 0);
    rig.add(door, EntityKind::Door, Some(true));
    let opened = CoreEvent::OpenStateChanged {
        tick: Tick(410),
        entity: door,
        open: true,
        by: None,
    };
    let dec = rig.step(410, &[opened], &q);
    assert!(chests.iter().any(|c| interacts_with(&dec, *c)), "{dec:?}");
}

/// With nothing else left, someone out of sight is gone to and talked to; a
/// goal in sight comes first.
#[test]
fn a_person_out_of_sight_is_talked_to_when_nothing_else_is_left() {
    let mut rig = Rig::new();
    let (npc, chest) = (EntityId::new(7, 0), EntityId::new(17, 0));
    rig.add(npc, EntityKind::Creature, None);
    rig.add(chest, EntityKind::Placeable, Some(false));
    let mut unseen = talk_affordance(npc);
    unseen.distance_mm = 25_000;
    unseen.line_of_sight = Some(false);
    let q = results(rig.player, vec![unseen.clone(), chest_affordance(chest)]);
    assert!(!interacts_with(&rig.step(10, &[], &q), npc));
    let mut rig = Rig::new();
    rig.add(npc, EntityKind::Creature, None);
    let dec = rig.step(10, &[], &results(rig.player, vec![unseen]));
    assert_eq!(dec.reasons[0].code, "talk_npc", "{dec:?}");
    assert!(interacts_with(&dec, npc), "{dec:?}");
}

// ---- route-v70: a terminal that takes the party away ---------------------------------

/// A writer sought is done when the leader was sent to use it and the module
/// changed: a terminal that takes the party away is used, though the bot
/// never stands beside it afterwards. One never ordered is still sought.
#[test]
fn a_terminal_that_takes_the_party_away_counts_as_used() {
    for ordered in [true, false] {
        let (mut rig, panel, q) = retalk_panel_rig();
        let writer = rig.graph.find("obj:m_b/placeable#5").expect("test value");
        rig.policy.seek_writer_for_tests(writer);
        let offered = if ordered {
            q
        } else {
            // It is not there to be used.
            rig.module.entities.retain(|d| d.id != panel);
            rig.snapshot = snapshot_of(rig.player);
            results(rig.player, Vec::new())
        };
        let dec = rig.step(10, &[], &offered);
        assert_eq!(interacts_with(&dec, panel), ordered, "{dec:?}");
        assert!(rig.policy.seeks_writer(writer));
        rig.module.module = "m_c".to_string();
        rig.module.entities.clear();
        rig.snapshot = snapshot_of(rig.player);
        let none = results(rig.player, Vec::new());
        let _ = rig.step(20, &[], &none);
        assert_eq!(rig.policy.seeks_writer(writer), !ordered);
    }
}

// ---- route-v71: a road the plan calls open ---------------------------------------------

/// In `m_b` with somebody to talk to, the way on to `m_c` and a terminal
/// another puzzle wants: what the first order goes for.
fn first_order_on_the_road(hint: &str) -> (bool, bool, bool) {
    let (mut rig, panel, q) = retalk_panel_rig();
    let plan = format!("main there journal:syn_q @{hint}:m_c\n");
    let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
    rig.policy = RoutePolicy::new("m_d").with_goals(plan);
    rig.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
    let writer = rig.graph.find("obj:m_b/placeable#5").expect("test value");
    rig.policy.seek_writer_for_tests(writer);
    let (npc, door) = (EntityId::new(7, 0), EntityId::new(21, 0));
    rig.add(npc, EntityKind::Creature, None);
    rig.module.entities.push(door_descriptor(door, 0));
    rig.add(door, EntityKind::Door, Some(false));
    let mut affs = vec![talk_affordance(npc)];
    for r in &q {
        if let QueryResult::Affordances(list) = r {
            affs.extend(list.iter().cloned());
        }
    }
    let q = results(rig.player, affs);
    let mut dec = rig.step(10, &[], &q);
    for tick in 11..16 {
        if !dec.commands.is_empty() {
            break;
        }
        dec = rig.step(tick, &[], &q);
    }
    (
        interacts_with(&dec, npc),
        interacts_with(&dec, panel),
        interacts_with(&dec, door),
    )
}

#[test]
fn on_a_direct_road_the_bot_stops_for_nobody_and_no_puzzle() {
    assert_eq!(first_order_on_the_road("at"), (true, false, false));
    assert_eq!(first_order_on_the_road("direct"), (false, false, true));
}

/// `@loot` empties the containers it names also on a `@direct` road, and no
/// other container.
#[test]
fn a_loot_hint_names_the_containers_to_empty() {
    // (route-v75) Not before its turn: a script the plan names first has not run.
    for (tag, before, opened) in [
        ("syn_locker", "", true),
        ("syn_other", "", false),
        ("syn_locker", "@ran:syn_power ", false),
    ] {
        let plan = format!("main there journal:syn_q @direct:syn_far {before}@loot:syn_locker\n");
        let mut rig = goal_rig(&plan);
        let chest = EntityId::new(17, 0);
        let mut desc = door_descriptor(chest, 3);
        desc.kind = EntityKind::Placeable;
        desc.tag = Some(tag.to_string());
        rig.module.entities.push(desc);
        rig.add(chest, EntityKind::Placeable, Some(false));
        let mut aff = chest_affordance(chest);
        aff.distance_mm = 30_000;
        aff.line_of_sight = Some(false);
        // (route-v90) An enemy out of sight beside it changes nothing.
        let guard = EntityId::new(18, 0);
        rig.add(guard, EntityKind::Creature, None);
        let mut watching = creature_affordance(guard, 30_000, true, true);
        watching.line_of_sight = Some(false);
        let dec = rig.step(10, &[], &results(rig.player, vec![aff, watching]));
        assert_eq!(interacts_with(&dec, chest), opened, "{tag}: {dec:?}");
    }
}

/// (route-v134) The bag a creature leaves is fetched, however far, when the plan
/// hunts that creature for an item, whichever step is worked on.
#[test]
fn the_bag_of_hunted_prey_is_fetched() {
    for (prey, opened) in [("syn_cannok*", true), ("syn_other", false)] {
        let plan = format!(
            "main there journal:syn_q @direct:syn_far\nmain part item:syn_part @direct:syn_far @kill:{prey}\n"
        );
        let mut rig = goal_rig(&plan);
        let (beast, bag) = (EntityId::new(66, 0), EntityId::new(66, 1));
        tagged_creature(&mut rig, beast, "Syn_Cannok3");
        rig.add(bag, EntityKind::Placeable, Some(false));
        let mut descriptor = door_descriptor(bag, 3);
        descriptor.kind = EntityKind::Placeable;
        descriptor.tag = Some("syn_bag".to_string());
        let created = CoreEvent::ObjectCreated {
            tick: Tick(10),
            descriptor,
            creator: Some(beast),
        };
        let mut aff = chest_affordance(bag);
        aff.distance_mm = 30_000;
        aff.line_of_sight = Some(false);
        let dec = rig.step(10, &[created], &results(rig.player, vec![aff]));
        assert_eq!(interacts_with(&dec, bag), opened, "{prey}: {dec:?}");
    }
}

/// (route-v127) A direct road passes the containers of a module by, unless the
/// plan has that module swept.
#[test]
fn a_sweep_word_empties_a_module_on_a_direct_road() {
    for (word, opened) in [
        ("", false),
        ("@sweep:*", true),
        ("@sweep:END_m01aa", true),
        ("@sweep:syn_other", false),
    ] {
        // The word holds for the whole plan, whichever step carries it.
        let plan =
            format!("main there journal:syn_q @direct:syn_far\nmain later journal:syn_r {word}\n");
        let mut rig = goal_rig(&plan);
        let q = far_container(&mut rig, 60_000);
        let dec = rig.step(10, &[], &q);
        assert_eq!(
            interacts_with(&dec, EntityId::new(17, 0)),
            opened,
            "{word}: {dec:?}"
        );
    }
}

/// (route-v129) Gas or a mine that hurts the leader is no living attacker: the
/// containers are emptied all the same. A creature's blow still holds them.
#[test]
fn a_trigger_that_hurts_the_leader_does_not_hold_the_loot() {
    for (kind, opened) in [(EntityKind::Trigger, true), (EntityKind::Creature, false)] {
        let mut rig = Rig::new();
        let (chest, source) = (EntityId::new(17, 0), EntityId::new(41, 0));
        rig.add(chest, EntityKind::Placeable, Some(false));
        rig.add(source, kind, None);
        let q = results(rig.player, vec![chest_affordance(chest)]);
        let mut hurt = effect_damage(10, 2, source);
        if let CoreEvent::Damaged { target, .. } = &mut hurt {
            *target = rig.player;
        }
        let dec = rig.step(10, &[hurt], &q);
        assert_eq!(interacts_with(&dec, chest), opened, "{kind:?}: {dec:?}");
    }
}

/// (route-v71) An order on a locked door that was broken off long ago does not
/// use up the time of the next one: the new order is let run.
#[test]
fn a_new_order_on_a_lock_has_its_own_time() {
    let mut rig = Rig::new();
    let locked = EntityId::new(34, 0);
    rig.add(locked, EntityKind::Door, Some(false));
    let mut door = locked_door_affordance(locked);
    door.extra.push(cotoroid_protocol::ExtraAction {
        action: cotoroid_protocol::ObjectAction::Security,
        unavailable: None,
    });
    let idle = results(rig.player, vec![door]);
    let mut busy = idle.clone();
    busy[0] = status_doing(
        rig.player,
        None,
        Some(CurrentActionView {
            action_id: ActionId(5),
            kind: ActionKind::Interact,
            phase: ActionPhase::Approaching,
            target: Some(ActionTargetView::Entity(locked)),
        }),
    );
    let committed = |dec: &Decision| {
        dec.reasons
            .iter()
            .any(|r| r.code == "locked_action_committed")
    };
    let picks = |dec: &Decision| {
        dec.commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Security { target, .. } if *target == locked))
    };
    assert!(interacts_with(&rig.step(10, &[], &idle), locked));
    // Ended for good, not called off (that one is given again, route-v83).
    let cut_short = vec![CoreEvent::InteractionFailed {
        tick: Tick(11),
        action: ActionId(5),
        actor: rig.player,
        target: locked,
        reason: cotoroid_protocol::InteractionFailure::NotAvailable(
            cotoroid_protocol::Unavailable::NoAction,
        ),
    }];
    let dec = rig.step(11, &cut_short, &idle);
    assert!(picks(&dec), "{dec:?}");
    let dec = rig.step(12, &[], &busy);
    assert!(committed(&dec), "{dec:?}");
    // Something else took the bot away; much later it tries the lock again.
    let dec = rig.step(5_000, &[], &idle);
    assert!(picks(&dec), "{dec:?}");
    assert!(committed(&rig.step(5_001, &[], &busy)));
}

/// (route-v75) The plan wants an object used that the leader cannot reach.
/// The bot does not walk out of the module after the first tries: the step
/// gets them back four times, and only then does it leave.
#[test]
fn a_plan_step_out_of_reach_is_tried_again_before_the_bot_leaves() {
    const TERM: EntityId = EntityId::new(45, 0);
    let (mut rig, _) = transition_trigger_rig();
    let plan = "main only module:m_d @use:syn_term\n";
    let plan = cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan");
    rig.policy = RoutePolicy::new("m_d").with_goals(plan);
    rig.module.entities.push(EntityDescriptor {
        id: TERM,
        kind: EntityKind::Placeable,
        tag: Some("syn_term".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: None,
        sound_audio: None,
    });
    rig.add(TERM, EntityKind::Placeable, None);
    let q = results(
        rig.player,
        vec![Affordance {
            target: TERM,
            kind: EntityKind::Placeable,
            action: Some(DefaultAction::Use),
            distance_mm: 20_000,
            in_range: false,
            line_of_sight: Some(false),
            hostile: None,
            open: None,
            locked: None,
            unavailable: None,
            extra: Vec::new(),
        }],
    );
    let (mut renewed, mut orders, mut ordered) = (0, 0, false);
    for t in (10..4_000).step_by(10) {
        let events = if ordered {
            vec![CoreEvent::InteractionFailed {
                tick: Tick(t),
                action: ActionId(t),
                actor: rig.player,
                target: TERM,
                reason: cotoroid_protocol::InteractionFailure::Unreachable,
            }]
        } else {
            Vec::new()
        };
        let dec = rig.step(t, &events, &q);
        ordered = goal_order(&dec, TERM);
        orders += u32::from(ordered);
        match dec.reasons[0].code.as_str() {
            "plan_steps_left" => renewed += 1,
            "walk_transition_trigger" => break,
            _ => {}
        }
    }
    assert_eq!(renewed, 4);
    assert!(orders > renewed, "{orders} orders");
}

/// (route-v75) A companion 40 m behind is being hit: the leader goes back to
/// it. One 5 m away fights beside the leader, and one nobody hits is left.
#[test]
fn the_leader_goes_back_to_a_companion_under_attack() {
    let goes_with = |at: i64, hit: bool, words: &str| {
        let mut rig = goal_rig(&format!(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 {words}\nmain third gameend\n"
        ));
        let (mate, foe) = (EntityId::new(50, 0), EntityId::new(51, 0));
        rig.add(mate, EntityKind::Creature, None);
        rig.add(foe, EntityKind::Creature, None);
        rig.snapshot.control.party = vec![rig.player, mate];
        for e in &mut rig.snapshot.entities {
            if e.id == mate || e.id == foe {
                e.position = Position::new(e.position.x_mm + at, e.position.y_mm, 0);
            }
        }
        let events = if hit {
            vec![hurt_by(9, mate, Some(foe), 5)]
        } else {
            Vec::new()
        };
        let q = results(rig.player, Vec::new());
        let dec = rig.step(10, &events, &q);
        dec.reasons.iter().any(|r| r.code == "go_back") && only_move(&dec).is_some()
    };
    let goes = |at: i64, hit: bool| goes_with(at, hit, "");
    assert!(goes(40_000, true));
    // (route-v128) Nor when the plan hunts: the foe is gone for.
    assert!(!goes_with(40_000, true, "@kill:syn_hound*"));
    assert!(!goes(5_000, true));
    assert!(!goes(40_000, false));
}

/// (route-v76) A walk to the exit that a fight cuts short is no try: after
/// five fights on the way the bot still goes for the exit.
#[test]
fn a_fight_on_the_way_to_the_exit_is_no_failed_try() {
    let (mut rig, _) = transition_trigger_rig();
    let foe = EntityId::new(60, 0);
    let calm = results(rig.player, Vec::new());
    let fight = results(
        rig.player,
        vec![creature_affordance(foe, 2_000, true, true)],
    );
    let is_walk = |d: &Decision| d.reasons[0].code == "walk_transition_trigger";
    let mut walks = 0;
    for round in 0..8u64 {
        let t = 10 + round * 7_000;
        // Under way, with a target: the walk lasts until its time is up.
        rig.snapshot.entities[0].target = Some(Position::new(500, 500, 0));
        walks += u32::from(is_walk(&rig.step(t, &[], &calm)));
        rig.add(foe, EntityKind::Creature, None);
        for e in &mut rig.snapshot.entities {
            e.in_combat = true;
        }
        rig.step(t + 10, &[], &fight);
        rig.snapshot.entities.retain(|e| e.id != foe);
        for e in &mut rig.snapshot.entities {
            e.in_combat = false;
        }
    }
    assert!(walks >= 6, "{walks} walks");
}

// ---- route-v77 ----------------------------------------------------------------

/// (route-v77) A try on a locked door whose script spawns something changes
/// the world: the same leader still waits before it tries again (one door
/// had been tried on every tick, and called a guard each time).
#[test]
fn a_locked_door_is_not_tried_again_at_once_when_the_try_changes_the_world() {
    let mut rig = Rig::new();
    let door = EntityId::new(9, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(rig.player, vec![locked_door_affordance(door)]);
    let tries = |rig: &mut Rig, from: u64| {
        (0..10u32)
            .filter(|i| {
                let guard = EntityId::new(100 + u32::try_from(from).unwrap() + i, 0);
                let dec = rig.step(from + u64::from(*i), &[], &q);
                rig.add(guard, EntityKind::Creature, None);
                matches!(dec.commands[..], [CoreCommand::Interact { target, .. }] if target == door)
            })
            .count()
    };
    assert_eq!(tries(&mut rig, 10), 1);
    assert_eq!(tries(&mut rig, 1_000), 1, "later it is tried once more");
}

/// (route-v77) A companion that leads hands the lead to the main character
/// when a fight starts, and only then.
#[test]
fn the_main_character_takes_the_lead_in_a_fight() {
    let lead_change = |foe_near: bool| {
        let (mut rig, member) = two_member_rig();
        rig.snapshot.control.leader = Some(member);
        let foe = EntityId::new(51, 0);
        rig.add(foe, EntityKind::Creature, None);
        let foes = if foe_near {
            for e in &mut rig.snapshot.entities {
                e.in_combat = true;
            }
            vec![creature_affordance(foe, 2_000, true, true)]
        } else {
            Vec::new()
        };
        let mut q = results(member, foes);
        q.push(status(rig.player, None));
        let dec = rig.step(10, &[], &q);
        matches!(dec.commands[..], [CoreCommand::SetLeader { actor }] if actor == rig.player)
    };
    assert!(lead_change(true));
    assert!(!lead_change(false));
}

/// (route-v132) A companion that gives the lead up on its way to a container
/// is sent at the foe first; one that fights already is left to it.
#[test]
fn the_companion_that_gives_the_lead_up_does_not_walk_on() {
    let foe = EntityId::new(51, 0);
    let run = |kind: ActionKind, target: EntityId| {
        let (mut rig, member) = two_member_rig();
        rig.snapshot.control.leader = Some(member);
        rig.add(foe, EntityKind::Creature, None);
        for e in &mut rig.snapshot.entities {
            e.in_combat = true;
        }
        let mut q = results(member, vec![creature_affordance(foe, 2_000, true, true)]);
        q[0] = status_doing(
            member,
            None,
            Some(CurrentActionView {
                action_id: ActionId(5),
                kind,
                phase: ActionPhase::Approaching,
                target: Some(ActionTargetView::Entity(target)),
            }),
        );
        q.push(status(rig.player, None));
        // One command a tick: the attack first, then the lead, though the
        // walk still shows.
        let first = rig.step(10, &[], &q).commands;
        let attacks = matches!(first[..], [CoreCommand::Attack { actor, target, queue: QueueMode::Replace }]
            if actor == member && target == foe);
        let last = if attacks {
            rig.step(11, &[], &q).commands
        } else {
            first
        };
        assert!(
            matches!(last[..], [CoreCommand::SetLeader { actor }] if actor == rig.player),
            "{last:?}"
        );
        attacks
    };
    assert!(run(ActionKind::Interact, EntityId::new(17, 0)));
    assert!(!run(ActionKind::Attack, foe));
}

/// (route-v144) Just after a bash no unseen foe is picked, so there is none
/// to send the companion at: it stops where it stands before it gives the
/// lead up.
#[test]
fn the_companion_that_gives_the_lead_up_after_a_bash_stops() {
    let (mut rig, member) = two_member_rig();
    rig.snapshot.control.leader = Some(member);
    let door = EntityId::new(34, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let mut with_door = results(member, vec![with_bash(locked_door_affordance(door))]);
    with_door.push(status(rig.player, None));
    let bashed_at = (10..40)
        .find(|t| is_bash(&rig.step(*t, &[], &with_door), door))
        .expect("a bash order is given");

    let foe = EntityId::new(51, 0);
    rig.add(foe, EntityKind::Creature, None);
    for e in &mut rig.snapshot.entities {
        e.in_combat = true;
    }
    let here = rig
        .snapshot
        .entities
        .iter()
        .find(|e| e.id == member)
        .expect("the member")
        .position;
    let mut q = results(member, vec![creature_affordance(foe, 12_000, true, false)]);
    q[0] = status_doing(
        member,
        None,
        Some(CurrentActionView {
            action_id: ActionId(5),
            kind: ActionKind::Interact,
            phase: ActionPhase::Approaching,
            target: Some(ActionTargetView::Entity(EntityId::new(17, 0))),
        }),
    );
    q.push(status(rig.player, None));
    let first = rig.step(bashed_at + 1, &[], &q).commands;
    assert!(
        matches!(first[..], [CoreCommand::MoveIntent { entity, target }]
            if entity == member && target == here),
        "{first:?}"
    );
    let then = rig.step(bashed_at + 2, &[], &q).commands;
    assert!(
        matches!(then[..], [CoreCommand::SetLeader { actor }] if actor == rig.player),
        "{then:?}"
    );
}

/// A pack item of the name `tag`.
fn named_item(id: u32, slot: u8, tag: &str) -> ItemView {
    ItemView {
        tag: tag.to_string(),
        ..pack_item(id, &[slot])
    }
}

/// Options of an item for `slot`, which the comparison says nothing of.
fn unrated_gear(item: ItemId, slot: u8, legal: bool) -> QueryResult {
    let QueryResult::ItemOptions(Some(mut opts)) = offered_gear(item, slot, Some(0)) else {
        unreachable!()
    };
    opts.equipment[0].legal = legal;
    QueryResult::ItemOptions(Some(opts))
}

/// (route-v145) A screen a script keeps black comes before its scene: the bot
/// gives no order that could wipe it, but not for ever and not in a fight.
#[test]
fn the_bot_waits_at_a_black_screen() {
    let acts = |black: bool, fight: bool, after: u64| {
        let mut rig = Rig::new();
        let chest = EntityId::new(17, 0);
        rig.add(chest, EntityKind::Placeable, Some(false));
        if black {
            rig.snapshot.presentation.fade.phase = cotoroid_protocol::FadePhase::Held;
        }
        let player = rig.player;
        let worn = vec![EquippedView {
            slot: 10,
            item: named_item(40, 10, "a_belt_01"),
        }];
        let pack = vec![named_item(41, 10, "a_belt_24")];
        let q = gear_results(player, pack, worn);
        let mut dec = rig.step(10, &[], &q);
        if fight {
            rig.snapshot.entities[0].in_combat = true;
        }
        for tick in 11..=10 + after {
            dec = rig.step(tick, &[], &q);
        }
        !has_reason(&dec, "black_screen")
    };
    assert!(acts(false, false, 0));
    assert!(!acts(true, false, 1));
    assert!(acts(true, true, 1));
    assert!(acts(true, false, 600));
}

/// (route-v148) It waits while the screen goes dark too, not while it clears.
#[test]
fn the_bot_waits_while_the_screen_goes_dark() {
    let waits = |direction| {
        let mut rig = Rig::new();
        rig.snapshot.presentation.fade.phase = cotoroid_protocol::FadePhase::Ramping;
        rig.snapshot.presentation.fade.direction = direction;
        let q = gear_results(rig.player, Vec::new(), Vec::new());
        let _ = rig.step(10, &[], &q);
        has_reason(&rig.step(11, &[], &q), "black_screen")
    };
    assert!(waits(cotoroid_protocol::FadeDirection::Out));
    assert!(!waits(cotoroid_protocol::FadeDirection::In));
}

/// (route-v145) A belt with a higher number than the one worn is put on, one
/// with a lower is not.
#[test]
fn a_belt_of_a_higher_rank_is_worn_instead() {
    let wears = |worn: &str, pack: &str| {
        let mut rig = Rig::new();
        let q = gear_results(
            rig.player,
            vec![named_item(41, 10, pack)],
            vec![EquippedView {
                slot: 10,
                item: named_item(40, 10, worn),
            }],
        );
        (10..14).any(|tick| {
            matches!(
                rig.step(tick, &[], &q).commands[..],
                [CoreCommand::Equip {
                    item: ItemId(41),
                    slot: 10,
                    ..
                }]
            )
        })
    };
    assert!(wears("a_belt_01", "a_belt_24"));
    assert!(wears("e_imp1_02", "e_imp2_02"));
    assert!(!wears("a_belt_24", "a_belt_01"));
    assert!(!wears("some_belt", "a_belt_24"), "cannot be told");
}

/// (route-v145) The game's comparison rates a belt 0 against any other: the
/// better one is kept for that, not sold as no better.
#[test]
fn a_large_order_is_made_in_parts() {
    let mut rig = goal_rig("main stocked item:syn_pack>=250 @buy:syn_pack:250\n");
    let store = EntityId::new(30, 0);
    let medpac = ItemId(900);
    let held = |units: u32| {
        let mut it = named_item(901, 4, "syn_pack");
        it.equip_slots = 0;
        it.usable = true;
        it.stack = units;
        it
    };
    let mut ev = store_opened(store, 40_000, false, vec![(medpac, 72)]);
    let CoreEvent::StoreOpened { stock, .. } = &mut ev else {
        unreachable!()
    };
    stock[0].item.tag = "syn_pack".to_string();
    let mut units = 54;
    let mut events = vec![ev];
    for tick in 10..20 {
        let q = store_results(
            rig.player,
            vec![held(units)],
            vec![
                stock_options(medpac, ItemUseCategory::HealingItem),
                stock_options(ItemId(901), ItemUseCategory::HealingItem),
            ],
        );
        let dec = rig.step(tick, &events, &q);
        events.clear();
        for c in &dec.commands {
            if let CoreCommand::Buy { count, .. } = c {
                assert!(*count <= 99, "{dec:?}");
                units += count;
            }
        }
    }
    assert_eq!(units, 250);
}

#[test]
fn a_belt_of_a_higher_rank_is_not_sold() {
    let sold = |pack: &str| {
        let mut rig = Rig::new();
        let store = EntityId::new(30, 0);
        let worn = QueryResult::Equipment(vec![EquippedView {
            slot: 10,
            item: named_item(40, 10, "a_belt_05"),
        }]);
        let belt = ItemId(41);
        // (route-v158) Two of a kind are kept, so a stack of three is held.
        let held = ItemView {
            stack: 3,
            ..named_item(belt.0, 10, pack)
        };
        let dec = store_visit_decision(
            &mut rig,
            store,
            0,
            vec![held],
            vec![worn, unrated_gear(belt, 10, true)],
        );
        dec.commands == sells(&rig, store, belt)
    };
    assert!(sold("a_belt_01"));
    assert!(!sold("a_belt_24"));
}

/// (route-v150) Body gear that bars the player's powers goes for gear that does
/// not, though the comparison rates it lower, and is not put on again; a
/// player whose powers it leaves alone keeps it.
#[test]
fn armour_that_bars_the_players_powers_is_changed() {
    for barred in [true, false] {
        let mut rig = Rig::new();
        let player = rig.player;
        let item = |id: u32, base_item: i32, tag: &str| ItemView {
            base_item,
            ..named_item(id, 1, tag)
        };
        let robe = ItemId(41);
        let suit = item(40, 100, "syn_suit");
        let worn = vec![EquippedView {
            slot: 1,
            item: suit,
        }];
        let mut valour = power(30, 10, false);
        valour.blocked = barred.then_some(cotoroid_protocol::CastRefusal::ForbiddenEquipment);
        let mut put_on = None;
        for tick in 10..400 {
            let first = rig.step(tick, &[], &[]);
            let mut q = gear_results(player, vec![item(41, 101, "syn_robe")], worn.clone());
            let QueryResult::ItemOptions(Some(mut opts)) = offered_gear(robe, 1, Some(-4)) else {
                unreachable!()
            };
            opts.equipment[0].legal = true;
            q.push(QueryResult::ItemOptions(Some(opts)));
            if first
                .queries
                .iter()
                .any(|q| matches!(q, Query::Powers { .. }))
            {
                q.push(QueryResult::Powers(vec![valour.clone()]));
            }
            let dec = rig.step(tick, &[], &q);
            if equip_slot(&dec) == Some(1) {
                put_on = Some(dec.commands);
                break;
            }
        }
        let wears = CoreCommand::Equip {
            actor: player,
            item: robe,
            slot: 1,
        };
        assert_eq!(put_on, barred.then(|| vec![wears]), "barred {barred}");
    }
}

/// (route-v182) A leader who knows powers does nothing else right after a change
/// of body gear: gear that bars them is changed back before a door is opened.
#[test]
fn new_armour_that_bars_powers_is_changed_back_at_once() {
    let mut rig = Rig::new();
    let player = rig.player;
    let item = |id: u32, base_item: i32, tag: &str| ItemView {
        base_item,
        ..named_item(id, 1, tag)
    };
    let (robe, suit) = (ItemId(41), ItemId(40));
    let mut wears_suit = false;
    let mut changes = Vec::new();
    let mut held = 0;
    for tick in 10..100 {
        let first = rig.step(tick, &[], &[]);
        let (on, off) = if wears_suit {
            (item(40, 100, "syn_suit"), item(41, 101, "syn_robe"))
        } else {
            (item(41, 101, "syn_robe"), item(40, 100, "syn_suit"))
        };
        let spare = off.item;
        // The suit turns up right after a regular reading of the powers.
        let pack = if tick < 45 { Vec::new() } else { vec![off] };
        let mut q = gear_results(player, pack, vec![EquippedView { slot: 1, item: on }]);
        let better = if spare == suit { 4 } else { -4 };
        let QueryResult::ItemOptions(Some(mut opts)) = offered_gear(spare, 1, Some(better)) else {
            unreachable!()
        };
        opts.equipment[0].legal = true;
        q.push(QueryResult::ItemOptions(Some(opts)));
        if first
            .queries
            .iter()
            .any(|q| matches!(q, Query::Powers { .. }))
        {
            let mut valour = power(30, 10, false);
            valour.blocked =
                wears_suit.then_some(cotoroid_protocol::CastRefusal::ForbiddenEquipment);
            q.push(QueryResult::Powers(vec![valour]));
            q.push(QueryResult::CharacterSheet(Some(force_sheet(
                player, 80, 80,
            ))));
        }
        let dec = rig.step(tick, &[], &q);
        held += u32::from(dec.reasons.iter().any(|r| r.code == "armor_settles"));
        for c in &dec.commands {
            if let CoreCommand::Equip { item, slot: 1, .. } = c {
                wears_suit = *item == suit;
                changes.push((tick, *item));
            }
        }
    }
    let [(first, a), (second, b)] = changes[..] else {
        panic!("{changes:?}")
    };
    assert_eq!((a, b), (suit, robe));
    assert!(second - first <= 4, "{changes:?}, held {held}");
}

/// (route-v150) Of one line of powers only the furthest is cast in a fight,
/// and none the worn gear bars.
#[test]
fn only_the_furthest_power_of_a_line_is_cast() {
    let mut better = power(31, 12, false);
    (better.line, better.tier) = (30, 1);
    let mut shut = power(32, 14, false);
    shut.blocked = Some(cotoroid_protocol::CastRefusal::ForbiddenEquipment);
    let lists = [vec![power(30, 10, false), better, shut]];
    let foe = EntityId::new(9, 0);
    let mut rig = Rig::new();
    rig.add(foe, EntityKind::Creature, None);
    let mut events: Vec<CoreEvent> = (30..33)
        .map(|spell| {
            effect_of(
                spell,
                cotoroid_protocol::EffectKind::ForceShield,
                rig.player,
            )
        })
        .collect();
    let mut out = Vec::new();
    for tick in 10..40 {
        let answers = fight_answers(rig.player, 95, foe);
        let dec = powered_step(&mut rig, tick, &events, answers, &lists);
        events.clear();
        if let Some((_, spell, ..)) = cast_of(&dec) {
            out.push(spell);
            events.push(CoreEvent::CastCompleted {
                tick: Tick(tick),
                action: ActId(1),
                caster: rig.player,
                spell,
                target: Some(rig.player),
                location: None,
                spent: 10,
                force_points: 100,
                impact_ran: true,
            });
        }
    }
    assert_eq!(out, vec![31]);
}

/// (route-v183) A fight in which the leader's friendly powers last 100 ticks:
/// what it casts, with the tick.
fn long_fight(list: Vec<cotoroid_protocol::PowerView>) -> Vec<(u64, i32)> {
    let foe = EntityId::new(9, 0);
    let mut rig = Rig::new();
    rig.add(foe, EntityKind::Creature, None);
    let spells: Vec<i32> = list.iter().map(|p| p.spell).collect();
    let mut events: Vec<CoreEvent> = spells
        .iter()
        .map(|s| effect_of(*s, cotoroid_protocol::EffectKind::ForceShield, rig.player))
        .collect();
    let mut out = Vec::new();
    for tick in 10..300 {
        let answers = fight_answers(rig.player, 95, foe);
        let dec = powered_step(
            &mut rig,
            tick,
            &events,
            answers,
            std::slice::from_ref(&list),
        );
        events.clear();
        if let Some((_, spell, ..)) = cast_of(&dec) {
            out.push((tick, spell));
            let mut lasts = effect_of(
                spell,
                cotoroid_protocol::EffectKind::ForceShield,
                rig.player,
            );
            if let CoreEvent::EffectApplied {
                duration, expires, ..
            } = &mut lasts
            {
                *duration = cotoroid_protocol::EffectDuration::Temporary;
                *expires = Some(Tick(tick + 100));
            }
            // Its look is over at once.
            let mut look = lasts.clone();
            if let CoreEvent::EffectApplied { kind, expires, .. } = &mut look {
                *kind = cotoroid_protocol::EffectKind::Visual;
                *expires = Some(Tick(tick + 5));
            }
            events.push(lasts);
            events.push(look);
            events.push(CoreEvent::CastCompleted {
                tick: Tick(tick),
                action: ActId(1),
                caster: rig.player,
                spell,
                target: Some(rig.player),
                location: None,
                spent: 10,
                force_points: 100,
                impact_ran: true,
            });
        }
    }
    out
}

/// (route-v183) A protective power is cast again in the same fight once it has
/// run out, and not before.
#[test]
fn a_lapsed_power_is_renewed_in_a_long_fight() {
    let cast = long_fight(vec![power(30, 10, false)]);
    assert!((2..=3).contains(&cast.len()), "{cast:?}");
    assert!(cast.windows(2).all(|w| w[1].0 - w[0].0 >= 100), "{cast:?}");
}

/// (route-v183) What the one power gives is not cast beside it.
#[test]
fn powers_that_another_gives_are_not_cast() {
    let named = |spell, cost, label: &str| {
        let mut p = power(spell, cost, false);
        p.label = label.to_string();
        p
    };
    let speed = named(30, 10, "FORCE_POWER_SPEED_MASTERY");
    let all = named(31, 12, "FORCE_POWER_FORCE_ENLIGHTENMENT");
    let cast = long_fight(vec![speed.clone(), all]);
    assert!(
        !cast.is_empty() && cast.iter().all(|c| c.1 == 31),
        "{cast:?}"
    );
    assert!(!long_fight(vec![speed]).is_empty());
}

/// (route-v150) The time a party waits for hit points does not count against
/// a side milestone.
#[test]
fn a_rest_does_not_use_up_an_optional_step() {
    let given_up = |wait: &str| {
        let mut rig = chain_rig("m_a");
        let plan = format!("side a journal:syn_q>=10{wait}\nmain b gameend\n");
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"))
            .with_goals(cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan"));
        (10..16_500_u64).any(|tick| {
            // A hit point every ten seconds, from 1 of 1000.
            let hp = 1 + i32::try_from(tick / 600).unwrap();
            let low = heal_results(rig.player, hp, 1_000, 0);
            let dec = rig.step(tick, &[], &low);
            dec.reasons
                .iter()
                .any(|r| r.code == "goal_changed" && r.explanation.contains("now working on b"))
        })
    };
    assert!(given_up(""));
    assert!(!given_up(" @wait:90"));
}

/// (route-v150) The bot never fills the off hand, so a weapon that is better
/// only there is sold; one better in the main hand is kept.
#[test]
fn a_weapon_better_only_in_the_off_hand_is_sold() {
    let sold = |main_hand: i32| {
        let mut rig = Rig::new();
        let store = EntityId::new(30, 0);
        let gun = ItemId(41);
        let QueryResult::ItemOptions(Some(mut opts)) = offered_gear(gun, 4, Some(main_hand)) else {
            unreachable!()
        };
        opts.equipment[0].legal = true;
        let mut off = opts.equipment[0].clone();
        off.slot = 5;
        off.comparison = Some(3);
        opts.equipment.push(off);
        let dec = store_visit_decision(
            &mut rig,
            store,
            0,
            vec![named_item(gun.0, 4, "syn_gun")],
            vec![QueryResult::ItemOptions(Some(opts))],
        );
        dec.commands == sells(&rig, store, gun)
    };
    assert!(sold(-10));
    assert!(!sold(10));
}

/// [`transition_trigger_rig`] with a plot trigger: the rig, the way out and
/// the plot trigger.
fn plot_trigger_rig() -> (Rig, EntityId, EntityId) {
    let (mut rig, exit) = transition_trigger_rig();
    let plot = EntityId::new(41, 0);
    let node = rig.graph.node(NodeKind::Object, "obj:m_b/trigger#1");
    rig.graph.set_attr(node, "kind", "trigger");
    let script = rig.graph.node(NodeKind::Script, "ncs:syn_enter");
    let global = rig.graph.node(NodeKind::Global, "global:syn_seen");
    let reader = rig.graph.node(NodeKind::Script, "ncs:syn_reader");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    rig.graph.edge(m_b, EdgeKind::Contains, node, "");
    rig.graph
        .edge(node, EdgeKind::RunsScript, script, "OnEnter");
    rig.graph.edge(script, EdgeKind::WritesGlobal, global, "1");
    rig.graph.edge(reader, EdgeKind::ReadsGlobal, global, "");
    rig.module.entities.push(EntityDescriptor {
        id: plot,
        kind: EntityKind::Trigger,
        tag: Some("syn_plot".to_string()),
        template: None,
        model: None,
        head: None,
        git_index: Some(1),
        sound_audio: None,
    });
    rig.add(plot, EntityKind::Trigger, None);
    rig.module.polygons.push(PolygonView {
        entity: plot,
        points: vec![
            Position::new(5_000, 0, 0),
            Position::new(6_000, 0, 0),
            Position::new(6_000, 1_000, 0),
            Position::new(5_000, 1_000, 0),
        ],
    });
    (rig, exit, plot)
}

/// (route-v87) On a road the plan calls open the way out comes before the
/// plot triggers of the module.
#[test]
fn a_direct_road_leaves_before_it_crosses_the_plot_triggers() {
    for (hint, leaves) in [("at", false), ("direct", true)] {
        let (mut rig, exit, plot) = plot_trigger_rig();
        let plan = format!("main there journal:syn_q @{hint}:m_c\n");
        let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
        rig.policy = RoutePolicy::new("m_c").with_goals(plan);
        rig.snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
        let q = results(rig.player, Vec::new());
        let dec = rig.step(10, &[], &q);
        let goal = dec.goal.as_ref().and_then(|g| g.entity_id);
        assert_eq!(goal, Some(if leaves { exit } else { plot }), "{dec:?}");
    }
}

/// (route-v77) A plot trigger beside a way out: walking into it took the
/// leader out of the module. Back in with nothing changed, the bot goes on to
/// its destination instead of walking into it again.
#[test]
fn a_plot_trigger_that_led_out_is_not_walked_into_again() {
    let (mut rig, exit, plot) = plot_trigger_rig();
    let q = results(rig.player, Vec::new());
    let goal = |d: &Decision| d.goal.as_ref().and_then(|g| g.entity_id);
    let first = rig.step(10, &[], &q);
    assert_eq!(goal(&first), Some(plot), "{first:?}");
    let home = std::mem::replace(&mut rig.module.module, "m_a".to_string());
    rig.step(60, &[], &q);
    rig.module.module = home;
    let back = rig.step(120, &[], &q);
    assert_eq!(goal(&back), Some(exit), "{back:?}");
}

// ---- route-v78 ----------------------------------------------------------------

/// (route-v78) Low, the leader uses the healing item seen to heal most, and
/// one not tried yet before it; not low, the first in the pack.
#[test]
fn a_very_low_leader_uses_the_strongest_healing_item() {
    const STRONG: ItemId = ItemId(101);
    let used = |hp: i32, seen: &[(i32, i32)]| {
        let mut rig = Rig::new();
        let mut q = heal_results(rig.player, hp, 100, 3);
        for r in &mut q {
            if let QueryResult::Inventory(items) = r {
                items.push(ItemView {
                    item: STRONG,
                    tag: "strong_medpac".to_string(),
                    ..items[0].clone()
                });
            }
        }
        let mut strong = stock_options(STRONG, ItemUseCategory::HealingItem);
        if let QueryResult::ItemOptions(Some(o)) = &mut strong {
            o.activation_power = Some(2);
        }
        q.push(strong);
        let events: Vec<CoreEvent> = seen
            .iter()
            .map(|&(spell, points)| {
                let mut e = effect_of(spell, cotoroid_protocol::EffectKind::Heal, rig.player);
                if let CoreEvent::EffectApplied { values, .. } = &mut e {
                    values.push(points);
                }
                e
            })
            .collect();
        rig.step(10, &events, &q)
            .commands
            .iter()
            .find_map(|c| match c {
                CoreCommand::UseItem { item, .. } => Some(*item),
                _ => None,
            })
    };
    assert_eq!(used(10, &[(1, 10), (2, 60)]), Some(STRONG));
    assert_eq!(used(10, &[(1, 60), (2, 10)]), Some(MEDPAC));
    assert_eq!(used(10, &[(1, 10)]), Some(STRONG), "not tried yet");
    assert_eq!(used(10, &[]), Some(MEDPAC), "nothing known: the first");
    assert_eq!(used(45, &[(1, 10), (2, 60)]), Some(MEDPAC), "not that low");
}

// ---- route-v79: two loops ------------------------------------------------------------

/// (route-v79) Whoever leads, the other member looks like the better one at
/// the lock: the lead goes round a few times, not on every tick.
#[test]
fn the_lead_is_not_handed_round_a_lock_for_ever() {
    let (mut rig, member) = two_member_rig();
    let door = EntityId::new(9, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let with_security = |actor: EntityId, ranks: i32| {
        let mut s = status(actor, None);
        if let QueryResult::CharacterStatus(Some(view)) = &mut s {
            view.skills.insert(6, ranks);
        }
        s
    };
    let mut handed = 0;
    for tick in 10..210 {
        let leader = rig.snapshot.control.leader.unwrap_or(rig.player);
        let other = if leader == member { rig.player } else { member };
        let mut q = results(leader, vec![locked_door_affordance(door)]);
        q[0] = with_security(leader, 0);
        q.push(with_security(other, 5));
        let mut dec = rig.step(tick, &[], &q);
        if dec.reasons[0].code == "query_member_affordances" {
            q.push(QueryResult::Affordances(vec![locked_door_affordance(door)]));
            dec = rig.step(tick, &[], &q);
        }
        for c in &dec.commands {
            if let CoreCommand::SetLeader { actor } = c {
                rig.snapshot.control.leader = Some(*actor);
                handed += 1;
            }
        }
    }
    assert!((1..=12).contains(&handed), "handed {handed} times");
}

/// (route-v79) A placeable whose first conversation wrote a gate and which only
/// barks afterwards: it is used again a few times and then left alone.
#[test]
fn a_placeable_that_only_barks_is_not_used_for_ever() {
    let (mut rig, panel, q) = retalk_panel_rig();
    let before = rig.snapshot.clone();
    let mut uses = 0;
    for round in 0..40u32 {
        let t = 10 + u64::from(round) * 400;
        let used = (0..3).any(|i| interacts_with(&rig.step(t + i, &[], &q), panel));
        uses += u32::from(used);
        rig.snapshot = menu_snapshot(rig.player, panel, &[1]);
        for e in &mut rig.snapshot.entities {
            if e.id == panel {
                e.kind = EntityKind::Placeable;
            }
        }
        if round > 0
            && let Some(d) = rig.snapshot.dialogue.as_mut()
        {
            d.replies.clear();
        }
        let _ = rig.step(t + 20, &[], &menu_identity());
        rig.snapshot = before.clone();
        let _ = rig.step(t + 40, &[ended(29)], &q);
    }
    assert!((1..=14).contains(&uses), "used {uses} times");
}

// ---- route-v80: two doors into one module ----------------------------------------------

/// (route-v80) Two doors lead to one module, to parts of it that do not meet.
/// When both are spent by the loop, the one not gone through yet comes first,
/// not the one that is nearer.
#[test]
fn of_two_doors_into_a_module_the_one_not_used_comes_first() {
    let (mut rig, near, _) = two_door_rig();
    let door = rig.graph.node(NodeKind::Object, "obj:m_b/door#2");
    let way = rig
        .graph
        .node(NodeKind::Transition, "transition:m_b/door#2");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let m_c = rig.graph.node(NodeKind::Module, "module:m_c");
    rig.graph.edge(m_b, EdgeKind::Contains, door, "");
    rig.graph.edge(door, EdgeKind::Transition, way, "");
    rig.graph.edge(way, EdgeKind::Leads, m_c, "");
    let other = EntityId::new(12, 0);
    rig.module.entities.push(door_descriptor(other, 2));
    rig.add(other, EntityKind::Door, Some(false));
    let doors = results(
        rig.player,
        vec![
            far_door_affordance(near, false),
            far_door_affordance(other, false),
        ],
    );
    let mut tick = 1;
    let first = rig.step(tick, &[], &doors);
    assert!(interacts_with(&first, near), "{first:?}");
    let mut dec = first;
    for n in 0..3 {
        rig.module.module = "m_c".to_string();
        tick += 1;
        rig.step(tick, &[died(tick, EntityId::new(90 + n, 0))], &doors);
        rig.module.module = "m_b".to_string();
        tick += 1;
        dec = rig.step(tick, &[], &doors);
        tick += 1;
    }
    let place = |d: EntityId| dec.candidates.iter().position(|c| c.entity_id == Some(d));
    assert!(place(other).is_some() && place(near).is_some(), "{dec:?}");
    assert!(place(other) < place(near), "{dec:?}");
}

// ---- route-v81: an object too hard to bash ---------------------------------------------

/// A hit of the player on `target` that takes `applied` of 9 points off it.
fn blow(rig: &Rig, tick: u64, target: EntityId, applied: i32) -> CoreEvent {
    CoreEvent::Damaged {
        tick: Tick(tick),
        target,
        source: Some(rig.player),
        cause: DamageCause::Effect,
        amount: 9,
        damage_type: 2,
        applied,
        prevented: None,
        hit_points: 60,
    }
}

/// (route-v81) Five hits in a row take nothing off a door: it is not bashed
/// again with what the leader holds, and the bot goes for the next goal.
/// Hits that do wear it down keep the bash going; a new weapon is tried.
#[test]
fn a_door_the_hits_do_not_wear_down_is_not_bashed_again() {
    let bashes = |applied: i32, new_weapon: bool, held: bool| {
        let (mut rig, locked, side) = two_door_rig();
        let q = results(
            rig.player,
            vec![
                with_bash(far_door_affordance(locked, true)),
                far_door_affordance(side, false),
            ],
        );
        let mut tick = 10;
        while !is_bash(&rig.step(tick, &[], &q), locked) {
            tick += 1;
            assert!(tick < 80, "never bashed");
        }
        let mut blows: Vec<CoreEvent> = (0..5).map(|_| blow(&rig, tick, locked, applied)).collect();
        for b in &mut blows {
            if let CoreEvent::Damaged { prevented, .. } = b {
                *prevented = held.then_some(DamagePrevented::MinOneHp);
            }
        }
        if new_weapon {
            blows.push(CoreEvent::ItemEquipped {
                tick: Tick(tick),
                owner: rig.player,
                item: ItemId(1),
                slot: 4,
                displaced: None,
            });
        }
        let mut again = 0;
        for n in 1..60 {
            let events = if n == 1 { blows.clone() } else { Vec::new() };
            if is_bash(&rig.step(tick + n, &events, &q), locked) {
                again += 1;
            }
        }
        again
    };
    assert_eq!(bashes(0, false, false), 0, "nothing comes off it");
    assert!(bashes(3, false, false) > 0, "it wears down");
    assert!(bashes(0, true, false) > 0, "another weapon");
    assert_eq!(bashes(0, false, true), 0, "held at one hit point (v162)");
}

/// (route-v163) An order to open a door is carried out as a bash, and the blows
/// take nothing off it: the order does not hold the bot there.
#[test]
fn an_order_does_not_hold_the_bot_at_what_blows_do_not_mark() {
    let next = |applied: i32| {
        let (mut rig, locked, side) = two_door_rig();
        let q = results(
            rig.player,
            vec![
                with_bash(far_door_affordance(locked, true)),
                far_door_affordance(side, false),
            ],
        );
        let mut tick = 10;
        while !is_bash(&rig.step(tick, &[], &q), locked) {
            tick += 1;
            assert!(tick < 80, "never bashed");
        }
        rig.policy.set_active_intent_for_tests(locked);
        let mut bashing = q.clone();
        bashing[0] = status_doing(rig.player, None, Some(attacking(locked)));
        let blows: Vec<CoreEvent> = (0..5).map(|_| blow(&rig, tick, locked, applied)).collect();
        let dec = rig.step(tick + 1, &blows, &bashing);
        dec.reasons[0].code == "active_intent_committed"
    };
    assert!(next(3), "a bash that wears it down goes on");
    assert!(!next(0), "one that does not is left");
}

/// (route-v85) Blows that do not mark a door bring out the plan's cutter; the
/// bash starts again with it, and the former weapon comes back when the door is
/// open. Without the word, or against a container, nothing is taken in hand.
/// How often the bot tries Security on a door it cannot bash, when each try
/// fails on a roll of `roll` with +10 against 25.
fn security_tries_at(roll: u32) -> usize {
    let (mut rig, locked, side) = two_door_rig();
    let mut door = far_door_affordance(locked, true);
    door.extra = vec![cotoroid_protocol::ExtraAction {
        action: cotoroid_protocol::ObjectAction::Security,
        unavailable: None,
    }];
    let q = vec![
        status(rig.player, None),
        QueryResult::Affordances(vec![door, far_door_affordance(side, false)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let mut tries = 0;
    let mut events = Vec::new();
    for tick in 10..120 {
        let dec = rig.step(tick, &events, &q);
        events.clear();
        if dec
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Security { target, .. } if *target == locked))
        {
            tries += 1;
            events.push(CoreEvent::UnlockAttempted {
                tick: Tick(tick),
                actor: rig.player,
                target: locked,
                method: cotoroid_protocol::UnlockMethod::Security,
                roll: Some(roll),
                bonus: 10,
                dc: 25,
                success: false,
            });
        }
    }
    tries
}

#[test]
fn a_lock_within_the_skill_is_tried_until_the_roll_is_good() {
    // A 15 opens it: an unlucky roll is no reason to stop.
    assert_eq!(security_tries_at(5), 20);
    // A failure on the best roll there is says the lock is beyond the skill.
    assert_eq!(security_tries_at(20), 3);
}

#[test]
fn the_plans_cutter_is_taken_to_a_door_too_hard_to_bash() {
    const PLAN: &str = "main a journal:syn_q>=10 @cutter:syn_torch\nmain b gameend\n";
    let run = |plan: &str, kind: EntityKind| {
        let (mut rig, locked, side) = two_door_rig();
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"))
            .with_goals(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan"));
        for e in &mut rig.snapshot.entities {
            if e.id == locked {
                e.kind = kind;
            }
        }
        let mut door = with_bash(far_door_affordance(locked, true));
        door.kind = kind;
        let mut q = gear_results(
            rig.player,
            vec![tagged(60, "syn_torch", &[4])],
            vec![EquippedView {
                slot: 4,
                item: tagged(61, "blade", &[4]),
            }],
        );
        q[1] = QueryResult::Affordances(vec![door, far_door_affordance(side, false)]);
        let wields = |dec: &Decision, n: u32| {
            dec.commands.iter().any(
                |c| matches!(c, CoreCommand::Equip { item, slot: 4, .. } if *item == ItemId(n)),
            )
        };
        let mut tick = 10;
        while !is_bash(&rig.step(tick, &[], &q), locked) {
            tick += 1;
            assert!(tick < 80, "never bashed");
        }
        let blows: Vec<CoreEvent> = (0..5).map(|_| blow(&rig, tick, locked, 0)).collect();
        let first = rig.step(tick + 1, &blows, &q);
        let taken = wields(&first, 60) || (2..20).any(|n| wields(&rig.step(tick + n, &[], &q), 60));
        if !taken {
            return (false, false, false);
        }
        tick += 20;
        let equipped = CoreEvent::ItemEquipped {
            tick: Tick(tick),
            owner: rig.player,
            item: ItemId(60),
            slot: 4,
            displaced: None,
        };
        let bashed = is_bash(&rig.step(tick, &[equipped], &q), locked)
            || (1..20).any(|n| is_bash(&rig.step(tick + n, &[], &q), locked));
        for e in &mut rig.snapshot.entities {
            if e.id == locked {
                e.open = Some(true);
            }
        }
        for r in &mut q {
            if let QueryResult::Inventory(pack) = r {
                *pack = vec![tagged(61, "blade", &[4])];
            }
        }
        let back = (20..40).any(|n| wields(&rig.step(tick + n, &[], &q), 61));
        (taken, bashed, back)
    };
    assert_eq!(run(PLAN, EntityKind::Door), (true, true, true));
    assert!(
        !run(
            "main a journal:syn_q>=10\nmain b gameend\n",
            EntityKind::Door
        )
        .0
    );
    assert!(!run(PLAN, EntityKind::Placeable).0, "only doors are cut");
}

// ---- route-v82: mines the party has found ----------------------------------------------

/// (route-v82) A mine the party has found is disarmed by the member best at
/// Demolitions, who gives the lead back once it is gone; each mine is tried
/// once, and not at all by a party without the skill.
#[test]
fn a_found_mine_is_disarmed_by_the_best_at_it() {
    let mine = EntityId::new(40, 0);
    let companion = EntityId::new(2, 0);
    let orders = |skill: i32, goes: bool| {
        let mut rig = Rig::new();
        rig.add(companion, EntityKind::Creature, None);
        rig.add(mine, EntityKind::Trigger, None);
        rig.snapshot.control.party.push(companion);
        let view = cotoroid_protocol::TrapView {
            entity: mine,
            base_type: 0,
            disarmable: true,
            laid: false,
        };
        rig.snapshot.traps = vec![view];
        let skilled = |who: EntityId, n: i32| {
            let QueryResult::CharacterStatus(Some(mut s)) = status(who, None) else {
                unreachable!()
            };
            s.skills.insert(1, n);
            QueryResult::CharacterStatus(Some(s))
        };
        let q = vec![skilled(rig.player, 0), skilled(companion, skill)];
        let mut seen = Vec::new();
        for tick in 1..80 {
            for c in rig.step(tick, &[], &q).commands {
                match c {
                    CoreCommand::SetLeader { actor } => {
                        rig.snapshot.control.leader = Some(actor);
                        seen.push(("lead", actor));
                    }
                    CoreCommand::DisarmTrap { actor, target, .. } => {
                        assert_eq!(target, mine);
                        seen.push(("disarm", actor));
                        if goes {
                            rig.snapshot.traps.clear();
                        }
                    }
                    _ => {}
                }
            }
        }
        (seen, rig.player)
    };
    for goes in [true, false] {
        let (seen, player) = orders(6, goes);
        assert_eq!(
            seen,
            [("lead", companion), ("disarm", companion), ("lead", player)]
        );
    }
    let (seen, _) = orders(0, true);
    assert!(seen.is_empty(), "{seen:?}");
}

// ---- route-v98: shop first, doors that only lead back --------------------------------

/// (route-v98) A milestone that still has to open a store here to buy goes to
/// its merchant before the containers; once the store was opened, or with
/// nothing to buy, the containers come first.
#[test]
fn a_shop_the_plan_needs_comes_before_the_sweep() {
    let chest = EntityId::new(17, 0);
    let merchant = EntityId::new(30, 0);
    let first = |plan: &str| {
        let mut rig = goal_rig(plan);
        let mut q = far_container(&mut rig, 60_000);
        tagged_creature(&mut rig, merchant, "Seller");
        for r in &mut q {
            if let QueryResult::Affordances(affs) = r {
                affs.push(creature_affordance(merchant, 20_000, false, false));
            }
        }
        for tick in 10..40 {
            for c in rig.step(tick, &[], &q).commands {
                if let CoreCommand::Interact { target, .. } = c {
                    return Some(target);
                }
            }
        }
        None
    };
    let here = Rig::new().module.module;
    assert_eq!(
        first(&format!(
            "main gear store:{here} @at:{here} @talk:Seller @buy:g_shield:2\n"
        )),
        Some(merchant)
    );
    assert_eq!(
        first(&format!("main gear store:{here} @at:{here} @talk:Seller\n")),
        Some(chest)
    );
}

/// (route-v98) A shut door in front of the trigger the party came by is a way
/// back: it is not opened on arrival. One away from the trigger is.
#[test]
fn a_door_before_the_trigger_back_is_not_opened_on_arrival() {
    let opened = |door_y: i64| {
        let mut rig = chain_rig("m_b");
        let node = rig.graph.node(NodeKind::Object, "obj:m_b/trigger#7");
        let way = rig
            .graph
            .node(NodeKind::Transition, "transition:m_b/trigger#7");
        let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
        let m_x = rig.graph.node(NodeKind::Module, "module:m_x");
        rig.graph.edge(m_b, EdgeKind::Contains, node, "");
        rig.graph.edge(node, EdgeKind::Transition, way, "");
        rig.graph.edge(way, EdgeKind::Leads, m_x, "");
        let trigger = EntityId::new(20, 0);
        let mut descriptor = door_descriptor(trigger, 7);
        descriptor.kind = EntityKind::Trigger;
        rig.module.entities.push(descriptor);
        rig.add(trigger, EntityKind::Trigger, None);
        let at = |x_mm: i64, y_mm: i64| Position {
            x_mm,
            y_mm,
            z_mm: 0,
        };
        rig.module.polygons.push(cotoroid_protocol::PolygonView {
            entity: trigger,
            points: vec![
                at(0, 8_000),
                at(3_000, 8_000),
                at(3_000, 10_000),
                at(0, 10_000),
            ],
        });
        let door = EntityId::new(21, 0);
        rig.add(door, EntityKind::Door, Some(false));
        rig.snapshot
            .entities
            .iter_mut()
            .find(|e| e.id == door)
            .expect("the door")
            .position = at(1_500, door_y);
        // The party comes from `m_x`.
        rig.module.module = "m_x".to_string();
        rig.step(1, &[], &results(rig.player, Vec::new()));
        rig.module.module = "m_b".to_string();
        let q = results(rig.player, vec![near_door_affordance(door, 2_000)]);
        interacts_with(&rig.step(2, &[], &q), door)
    };
    assert!(!opened(6_000));
    assert!(opened(1_000));
    // (route-v100) Nor one behind the trigger, which the walk would cross.
    assert!(!opened(14_000));
}

/// (route-v98) A door whose approach a script calls off each time is left
/// after a few tries, until the world changes.
#[test]
fn a_door_a_script_throws_the_party_back_from_is_left() {
    let mut rig = Rig::new();
    let door = EntityId::new(21, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(rig.player, vec![near_door_affordance(door, 2_000)]);
    let cut = |tick: u64, player: EntityId| CoreEvent::InteractionFailed {
        tick: cotoroid_protocol::Tick(tick),
        action: cotoroid_protocol::ActionId(tick),
        actor: player,
        target: door,
        reason: cotoroid_protocol::InteractionFailure::Cancelled(
            cotoroid_protocol::CancelCause::ClearAllActions,
        ),
    };
    let mut tries = 0;
    let mut ordered = false;
    for tick in 1..60 {
        let events = if ordered {
            vec![cut(tick, rig.player)]
        } else {
            Vec::new()
        };
        ordered = interacts_with(&rig.step(tick, &events, &q), door);
        tries += u32::from(ordered);
    }
    assert_eq!(tries, 3);
    let again = (60..70).any(|tick| {
        let events = if tick == 60 {
            vec![died(60, EntityId::new(99, 0))]
        } else {
            Vec::new()
        };
        interacts_with(&rig.step(tick, &events, &q), door)
    });
    assert!(again);
}

/// (route-v99) The map is answered with the row the plan names while the
/// destination's own planet is closed.
#[test]
fn the_map_row_the_plan_names_is_flown_to() {
    let pick = |plan: &str| {
        let mut rig = goal_rig(plan);
        rig.snapshot.control.context = PlayContext::GalaxyMap;
        let rows = [
            (2, "Ship", true),
            (9, "Xyzzy", false),
            (10, "Station", true),
            (11, "Elsewhere", true),
        ];
        let answer = [QueryResult::GalaxyMap(Some(map(2, &rows)))];
        rig.step(10, &[], &answer).commands
    };
    let named = pick("main there module:201xyz @direct:201xyz @fly:Station\n");
    assert!(
        matches!(named[..], [CoreCommand::ChoosePlanet { planet: 10 }]),
        "{named:?}"
    );
    let plain = pick("main there module:201xyz @direct:201xyz\n");
    assert!(
        matches!(plain[..], [CoreCommand::CancelGalaxyMap]),
        "{plain:?}"
    );
}

/// (route-v99) The map of a ship the party comes back to is asked again: the
/// next leg may go to another planet.
#[test]
fn the_map_is_asked_again_on_the_next_visit_aboard() {
    let (mut rig, console, _) = ship_rig();
    let q = results(rig.player, vec![]);
    assert!(interacts_with(&rig.step(10, &[], &q), console));
    rig.snapshot.control.context = PlayContext::GalaxyMap;
    let answer = [QueryResult::GalaxyMap(None)];
    rig.step(20, &[], &answer);
    rig.snapshot.control.context = PlayContext::World;
    assert!(!interacts_with(&rig.step(30, &[], &q), console));
    rig.module.module = "port".to_string();
    rig.step(40, &[], &q);
    rig.module.module = "ship".to_string();
    let back = (50..60).any(|t| interacts_with(&rig.step(t, &[], &q), console));
    assert!(back);
}

#[test]
fn a_foe_that_heals_the_others_is_fought_first() {
    let mut rig = Rig::new();
    let (near, mender) = (EntityId::new(6, 0), EntityId::new(7, 0));
    rig.add(near, EntityKind::Creature, None);
    rig.add(mender, EntityKind::Creature, None);
    rig.snapshot.entities[0].in_combat = true;
    let foes = |seen: bool| {
        results(
            rig_player(),
            vec![
                creature_affordance(near, 3_000, true, true),
                creature_affordance(mender, 9_000, true, seen),
            ],
        )
    };
    assert_eq!(
        rig.step(5, &[], &foes(true)).commands,
        vec![attack(rig.player, near)]
    );
    let heal = |by: EntityId, target: EntityId| {
        let mut ev = effect_of(-1, cotoroid_protocol::EffectKind::Heal, target);
        if let CoreEvent::EffectApplied { creator, .. } = &mut ev {
            *creator = Some(by);
        }
        ev
    };
    // One that heals itself is no healer, and one out of sight is not sought.
    assert!(!has_attack(&rig.step(
        6,
        &[heal(mender, mender)],
        &foes(true)
    )));
    assert!(!has_attack(&rig.step(
        7,
        &[heal(mender, near)],
        &foes(false)
    )));
    assert_eq!(
        rig.step(8, &[], &foes(true)).commands,
        vec![attack(rig.player, mender)]
    );
}

#[test]
fn no_more_powers_are_cast_at_a_foe_that_resisted_two() {
    let cast_after = |landed: bool| {
        let mut rig = Rig::new();
        let foe = EntityId::new(9, 0);
        rig.add(foe, EntityKind::Creature, None);
        let lists = [vec![power(20, 10, true)]];
        let by_us = |kind, at: u64| {
            let mut ev = effect_of(20, kind, foe);
            if let CoreEvent::EffectApplied { creator, tick, .. } = &mut ev {
                *creator = Some(rig_player());
                *tick = Tick(at);
            }
            ev
        };
        let resisted = cotoroid_protocol::EffectKind::ForceResisted;
        let mut seen = vec![by_us(resisted, 5), by_us(resisted, 6)];
        if landed {
            seen.push(by_us(cotoroid_protocol::EffectKind::Stunned, 7));
        }
        let answers = fight_answers(rig.player, 90, foe);
        cast_of(&powered_step(&mut rig, 10, &seen, answers, &lists))
    };
    assert_eq!(cast_after(false), None);
    assert!(cast_after(true).is_some());
}

fn rig_player() -> EntityId {
    Rig::new().player
}

/// (route-v119) A resisted power that still does half its damage was resisted
/// all the same.
#[test]
fn half_the_damage_of_a_resisted_power_is_no_success() {
    let mut rig = Rig::new();
    let foe = EntityId::new(9, 0);
    rig.add(foe, EntityKind::Creature, None);
    let by_us = |kind, at: u64| {
        let mut ev = effect_of(20, kind, foe);
        if let CoreEvent::EffectApplied { creator, tick, .. } = &mut ev {
            *creator = Some(rig_player());
            *tick = Tick(at);
        }
        ev
    };
    let seen: Vec<_> = [5, 6]
        .into_iter()
        .flat_map(|at| {
            [
                by_us(cotoroid_protocol::EffectKind::ForceResisted, at),
                by_us(cotoroid_protocol::EffectKind::Damage, at),
            ]
        })
        .collect();
    let answers = fight_answers(rig.player, 90, foe);
    let lists = [vec![power(20, 10, true)]];
    let dec = powered_step(&mut rig, 10, &seen, answers, &lists);
    assert_eq!(cast_of(&dec), None);
}

/// (route-v119) Against a foe with more hit points than its own the leader
/// uses a healing item as soon as it heals in full; against another it waits.
#[test]
fn a_long_fight_is_healed_before_half_the_hit_points_are_gone() {
    let heals = |foe_hp: i32, hp: i32| {
        let mut rig = Rig::new();
        let foe = EntityId::new(9, 0);
        rig.add(foe, EntityKind::Creature, None);
        for e in &mut rig.snapshot.entities {
            e.in_combat = true;
        }
        let mut q = heal_results(rig.player, hp, 100, 9);
        q.push(hurt_status(foe, foe_hp, foe_hp));
        let mut seen = effect_of(1, cotoroid_protocol::EffectKind::Heal, rig.player);
        if let CoreEvent::EffectApplied { values, .. } = &mut seen {
            values.push(30);
        }
        rig.step(10, &[seen], &q)
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::UseItem { .. }))
    };
    assert!(heals(400, 70), "30 of 30 lost");
    assert!(!heals(400, 75), "some would be lost");
    assert!(!heals(90, 70), "a lesser foe");
}

/// (route-v168, v171) A leader who waits alone for the hit points uses medpacs
/// meanwhile with plenty of them; with few, or in a party, only waits.
#[test]
fn a_lone_leader_who_waits_uses_plenty_of_medpacs() {
    let used = |units: u32, members: u32| {
        let (mut rig, _) = wait_rig();
        rig.snapshot.control.party = (0..members)
            .map(|n| match n {
                0 => rig.player,
                n => EntityId::new(60 + n, 0),
            })
            .collect();
        let q = heal_results(rig.player, 50, 100, units);
        let mut seen = effect_of(1, cotoroid_protocol::EffectKind::Heal, rig.player);
        if let CoreEvent::EffectApplied { values, .. } = &mut seen {
            values.push(30);
        }
        healed(&rig.step(8, &[seen], &q)) || (9..40).any(|t| healed(&rig.step(t, &[], &q)))
    };
    assert!(used(80, 1));
    assert!(!used(5, 1), "few");
    assert!(!used(80, 3), "a party's wait costs nothing");
}

/// (route-v169) A medpac used from a stack is still known to heal: the next one
/// is used as well while the party waits.
#[test]
fn a_waiting_party_uses_medpac_after_medpac() {
    let (mut rig, _) = wait_rig();
    let q = heal_results(rig.player, 50, 100, 80);
    let mut seen = effect_of(1, cotoroid_protocol::EffectKind::Heal, rig.player);
    if let CoreEvent::EffectApplied { values, .. } = &mut seen {
        values.push(5);
    }
    let mut events = vec![seen];
    let mut uses = 0;
    for t in 8..400 {
        // The answer about the medpac comes once.
        let answers = if t == 8 { &q[..] } else { &q[..4] };
        let dec = rig.step(t, &events, answers);
        events.clear();
        if healed(&dec) {
            uses += 1;
            events.push(CoreEvent::ItemUsed {
                tick: Tick(t),
                action: ActionId(t),
                actor: rig.player,
                item: MEDPAC,
                base_item: 1,
                spell: 1,
                target: Some(rig.player),
                charges_left: 0,
                stack_left: 79,
                consumed: false,
            });
        }
    }
    assert!(uses > 3, "used {uses}");
}

/// (route-v168) The foe beside the leader that does most of the damage is fought
/// before the small one under attack; not one that did as little.
#[test]
fn the_foe_that_hurts_most_is_fought_first() {
    let turns = |dealt: i32| {
        let mut rig = Rig::new();
        let small = EntityId::new(9, 0);
        let great = EntityId::new(10, 0);
        for foe in [small, great] {
            rig.add(foe, EntityKind::Creature, None);
        }
        let mut q = results(
            rig.player,
            vec![
                creature_affordance(small, 1_000, true, true),
                creature_affordance(great, 2_000, true, true),
            ],
        );
        q.push(hurt_status(small, 260, 260));
        q.push(hurt_status(great, 260, 260));
        rig.step(10, &[], &q);
        let blows = [
            hurt_by(11, rig.player, Some(small), 20),
            hurt_by(11, rig.player, Some(great), dealt),
        ];
        rig.step(11, &blows, &q);
        (12..400).any(|t| {
            let dec = rig.step(t, &[], &q);
            dec.commands.iter().any(|c| match c {
                CoreCommand::Attack { target, .. } | CoreCommand::ModeAttack { target, .. } => {
                    *target == great
                }
                _ => false,
            })
        })
    };
    assert!(turns(200));
    assert!(!turns(25));
}

/// (route-v167) With plenty of medpacs the leader heals as soon as none of it is
/// lost, against any foe; with few it waits for the need.
#[test]
fn plenty_of_medpacs_are_used_early() {
    let heals = |units: u32, hp: i32, fights: bool| {
        let mut rig = Rig::new();
        let foe = EntityId::new(9, 0);
        rig.add(foe, EntityKind::Creature, None);
        for e in &mut rig.snapshot.entities {
            e.in_combat = fights;
        }
        let mut q = heal_results(rig.player, hp, 100, units);
        q.push(hurt_status(foe, 90, 90));
        let mut seen = effect_of(1, cotoroid_protocol::EffectKind::Heal, rig.player);
        if let CoreEvent::EffectApplied { values, .. } = &mut seen {
            values.push(30);
        }
        rig.step(10, &[seen], &q)
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::UseItem { .. }))
    };
    assert!(heals(80, 70, true), "plenty");
    assert!(!heals(80, 75, true), "some would be lost");
    assert!(!heals(9, 70, true), "few");
}

/// (route-v102) A script that calls the leader off on the way to a locked
/// container does not use up its tries: the lock is neither bashed for it nor
/// walked to for ever.
#[test]
fn a_lock_a_script_keeps_the_leader_from_is_not_bashed() {
    let mut rig = Rig::new();
    let chest = EntityId::new(35, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    let mut aff = locked_door_affordance(chest);
    aff.kind = EntityKind::Placeable;
    for action in [
        cotoroid_protocol::ObjectAction::Security,
        cotoroid_protocol::ObjectAction::Bash,
    ] {
        aff.extra.push(cotoroid_protocol::ExtraAction {
            action,
            unavailable: None,
        });
    }
    let q = results(rig.player, vec![aff]);
    let (mut picked, mut bashed, mut events) = (0, 0, Vec::new());
    for t in (10..20_000).step_by(10) {
        // A death elsewhere changes the world: the chest is tried again.
        if t % 5_000 == 0 {
            events.push(died(t, EntityId::new(99, 0)));
        }
        let dec = rig.step(t, &events, &q);
        events.clear();
        for c in &dec.commands {
            let on_chest = match c {
                CoreCommand::Interact { target, .. } => *target == chest,
                CoreCommand::Security { target, .. } => {
                    picked += u32::from(*target == chest);
                    *target == chest
                }
                CoreCommand::Bash { target, .. } => {
                    bashed += u32::from(*target == chest);
                    *target == chest
                }
                _ => false,
            };
            if on_chest {
                events.push(CoreEvent::InteractionFailed {
                    tick: Tick(t),
                    action: ActionId(t),
                    actor: rig.player,
                    target: chest,
                    reason: cotoroid_protocol::InteractionFailure::Cancelled(
                        cotoroid_protocol::CancelCause::ClearAllActions,
                    ),
                });
            }
        }
    }
    assert_eq!(bashed, 0, "picked {picked} times");
    assert!((1..=9).contains(&picked), "picked {picked} times");
}

/// (route-v104) A click on the map console that a scene calls off is no try:
/// the map is asked for again after the scene, however many there are.
#[test]
fn a_map_click_a_scene_calls_off_is_no_try() {
    let (mut rig, console, _) = ship_rig();
    let q = results(rig.player, vec![]);
    let mut clicks = 0;
    let mut events = Vec::new();
    for t in (10..60).step_by(10) {
        let dec = rig.step(t, &events, &q);
        events.clear();
        if interacts_with(&dec, console) {
            clicks += u32::from(dec.reasons[0].code == "use_console");
            events.push(CoreEvent::InteractionFailed {
                tick: Tick(t),
                action: ActionId(t),
                actor: rig.player,
                target: console,
                reason: cotoroid_protocol::InteractionFailure::Cancelled(
                    cotoroid_protocol::CancelCause::ClearAllActions,
                ),
            });
        }
    }
    assert_eq!(clicks, 5);
}

/// (route-v122) A talk the plan wants aboard the ship comes before the map;
/// without it the map is opened.
#[test]
fn a_talk_the_plan_wants_aboard_comes_before_the_map() {
    for (at, talks) in [("ship", true), ("xyz_m01aa", false)] {
        let (mut rig, console, _) = ship_rig();
        let plan = format!("main talk journal:syn_q>=10 @at:{at} @talk:syn_npc\n");
        let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
        rig.policy = RoutePolicy::new("xyz_m01aa").with_goals(plan);
        let npc = EntityId::new(20, 0);
        tagged_creature(&mut rig, npc, "syn_npc");
        let aff = creature_affordance(npc, 5000, false, true);
        let q = results(rig.player, vec![aff]);
        let dec = rig.step(10, &[], &q);
        assert_eq!(interacts_with(&dec, npc), talks, "{:?}", dec.reasons);
        assert_eq!(interacts_with(&dec, console), !talks, "{:?}", dec.reasons);
    }
}

/// (route-v123) A reply that costs a companion's influence gives way to a
/// plain one, and that to one that raises it.
#[test]
fn a_reply_that_raises_influence_comes_first_and_one_that_lowers_it_last() {
    let pick = |marks: [Option<&str>; 2]| {
        let mut rig = Rig::new();
        let npc = EntityId::new(7, 0);
        rig.snapshot = menu_snapshot(rig.player, npc, &[0, 1]);
        let mut graph = PlotGraph::new("test");
        let e0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
        for (i, mark) in marks.iter().enumerate() {
            let r = graph.node(NodeKind::DialogueNode, &format!("dlg:test_menu#r{i}"));
            graph.edge(e0, EdgeKind::Next, r, "");
            if let Some(mark) = mark {
                let s = graph.node(NodeKind::Script, &format!("script:syn_{i}"));
                graph.set_attr(s, mark, "true");
                graph.edge(r, EdgeKind::RunsScript, s, "action");
            }
        }
        rig.graph = graph;
        chosen_reply(&rig.step(10, &[], &menu_identity()))
    };
    assert_eq!(pick([None, None]), Some(0));
    assert_eq!(pick([None, Some("influence_up")]), Some(1));
    assert_eq!(pick([Some("influence_down"), None]), Some(1));
    assert_eq!(
        pick([Some("influence_down"), Some("influence_up")]),
        Some(1)
    );
    assert_eq!(
        pick([Some("influence_up"), Some("influence_down")]),
        Some(0)
    );
}

/// (route-v149) Of replies otherwise alike, the one that moves the alignment
/// the way the plan leans comes first; a plan that leans to neither side keeps
/// the first.
#[test]
fn a_plan_that_leans_takes_the_reply_of_its_side() {
    let pick = |lean: &str, marks: [Option<&str>; 2]| {
        let mut rig = Rig::new();
        let npc = EntityId::new(7, 0);
        rig.snapshot = menu_snapshot(rig.player, npc, &[0, 1]);
        let mut graph = PlotGraph::new("test");
        let e0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
        for (i, mark) in marks.iter().enumerate() {
            let r = graph.node(NodeKind::DialogueNode, &format!("dlg:test_menu#r{i}"));
            graph.edge(e0, EdgeKind::Next, r, "");
            if let Some(mark) = mark {
                let s = graph.node(NodeKind::Script, &format!("script:syn_{i}"));
                graph.set_attr(s, mark, "true");
                graph.edge(r, EdgeKind::RunsScript, s, "action");
            }
        }
        rig.graph = graph;
        let plan = format!("{lean}\nmain go module:xyz_m01aa\n");
        let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
        rig.policy = RoutePolicy::new("xyz_m01aa").with_goals(plan);
        chosen_reply(&rig.step(10, &[], &menu_identity()))
    };
    let (dark, light) = (Some("align_dark"), Some("align_light"));
    assert_eq!(pick("lean dark", [light, dark]), Some(1));
    assert_eq!(pick("lean dark", [None, dark]), Some(1));
    assert_eq!(pick("lean dark", [light, None]), Some(1));
    assert_eq!(pick("lean light", [dark, light]), Some(1));
    assert_eq!(pick("", [light, dark]), Some(0));
    // What a companion thinks comes before it.
    assert_eq!(pick("lean dark", [Some("influence_up"), dark]), Some(0));
    assert!(cotoroid_playtest::goals::GoalPlan::parse("lean grey\nmain go level>=2\n").is_err());
}

/// (route-v123) A step with `@needs:crew` talks to the people aboard before
/// the map, also those nobody sees from here.
#[test]
fn the_crew_is_heard_before_the_map_when_the_step_says_so() {
    for (needs, talks) in [(" @needs:crew", true), ("", false)] {
        let (mut rig, console, _) = ship_rig();
        let plan = format!("main go module:xyz_m01aa{needs}\n");
        let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
        rig.policy = RoutePolicy::new("xyz_m01aa").with_goals(plan);
        let npc = EntityId::new(20, 0);
        tagged_creature(&mut rig, npc, "syn_npc");
        let aff = creature_affordance(npc, 9000, false, false);
        let q = results(rig.player, vec![aff]);
        let dec = rig.step(10, &[], &q);
        assert_eq!(interacts_with(&dec, npc), talks, "{:?}", dec.reasons);
        assert_eq!(interacts_with(&dec, console), !talks, "{:?}", dec.reasons);
    }
}

/// (route-v172) A step that finishes the ship hears the crew, and flies nowhere
/// when nobody is left to hear.
#[test]
fn a_step_that_finishes_the_ship_stays_aboard() {
    let (mut rig, console, _) = ship_rig();
    let here = rig.module.module.clone();
    let plan = format!("side crew dead:never @clear:{here}\nmain go module:xyz_m01aa\n");
    let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
    rig.policy = RoutePolicy::new("xyz_m01aa").with_goals(plan);
    let npc = EntityId::new(20, 0);
    tagged_creature(&mut rig, npc, "syn_npc");
    let q = results(
        rig.player,
        vec![creature_affordance(npc, 9000, false, false)],
    );
    let dec = rig.step(10, &[], &q);
    assert!(interacts_with(&dec, npc), "{:?}", dec.reasons);
    let none = results(rig.player, Vec::new());
    for t in 11..60 {
        let dec = rig.step(t, &[], &none);
        assert!(!interacts_with(&dec, console), "{:?}", dec.reasons);
    }
}

/// (route-v178) Nor is the map used during a side step to be done aboard, as it
/// is when the step lies elsewhere.
#[test]
fn a_side_step_aboard_keeps_the_party_on_the_ship() {
    for (aboard, flies) in [(true, false), (false, true)] {
        let (mut rig, console, _) = ship_rig();
        let place = if aboard {
            rig.module.module.clone()
        } else {
            "xyz_m01aa".to_string()
        };
        let plan =
            format!("side talk journal:syn_q>=10 @direct:{place}\nmain go module:xyz_m01aa\n");
        let plan = cotoroid_playtest::goals::GoalPlan::parse(&plan).expect("a plan");
        rig.policy = RoutePolicy::new("xyz_m01aa").with_goals(plan);
        let none = results(rig.player, Vec::new());
        let used = (11..60).any(|t| interacts_with(&rig.step(t, &[], &none), console));
        assert_eq!(used, flies, "aboard {aboard}");
    }
}

/// (route-v105) Of three strong foes or more the weakest within reach is
/// fought first; of two, or of weak ones, the nearest as before.
#[test]
fn in_a_hard_fight_against_several_the_weakest_comes_first() {
    let first = |hit_points: &[i32]| {
        let mut rig = Rig::new();
        rig.snapshot.entities[0].in_combat = true;
        let mut affordances = Vec::new();
        let mut known = Vec::new();
        for (i, hp) in hit_points.iter().enumerate() {
            let id = EntityId::new(10 + i as u32, 0);
            rig.add(id, EntityKind::Creature, None);
            affordances.push(creature_affordance(
                id,
                2_000 + i as u64 * 1_000,
                true,
                true,
            ));
            known.push(hurt_status(id, *hp, *hp));
        }
        let mut q = results(rig.player, affordances);
        q.extend(known);
        let dec = rig.step(5, &[], &q);
        (0..hit_points.len() as u32)
            .find(|i| dec.commands == vec![attack(rig.player, EntityId::new(10 + i, 0))])
    };
    assert_eq!(first(&[150, 110, 100]), Some(2));
    assert_eq!(first(&[200, 110]), Some(0));
    assert_eq!(first(&[30, 25, 20]), Some(0));
}

/// (route-v143) In a hard fight against several the leader leaves a foe it
/// hardly hits for one it fells in half the rounds, and not for a little less.
#[test]
fn in_a_hard_fight_the_leader_turns_to_who_falls_much_sooner() {
    let turns = |hit_boss: u32| {
        let mut rig = Rig::new();
        rig.snapshot.entities[0].in_combat = true;
        let foes: Vec<EntityId> = (10..14).map(|i| EntityId::new(i, 0)).collect();
        let mut affordances = Vec::new();
        for (i, id) in foes.iter().enumerate() {
            rig.add(*id, EntityKind::Creature, None);
            affordances.push(creature_affordance(
                *id,
                2_000 + i as u64 * 1_000,
                true,
                true,
            ));
        }
        // Nothing is known of them yet: the nearest is fought.
        let dec = rig.step(5, &[], &results(rig.player, affordances.clone()));
        assert_eq!(dec.commands, vec![attack(rig.player, foes[0])]);
        let mut q = results(rig.player, affordances);
        for (i, id) in foes.iter().enumerate() {
            let hp = if i == 0 { 90 } else { 80 };
            q.push(hurt_status(*id, hp, hp));
            let hit = if i == 0 { hit_boss } else { 60 };
            q.push(preview(rig.player, *id, None, hit, 2));
        }
        let dec = rig.step(6, &[], &q);
        dec.commands == vec![attack(rig.player, foes[1])]
    };
    assert!(turns(25), "one swing in four");
    assert!(!turns(40), "hardly sooner");
}

/// (route-v107) A container the leader has just opened is emptied before the
/// plan's next step.
#[test]
fn an_opened_bag_is_emptied_before_the_next_hunt() {
    const BAG: EntityId = EntityId::new(43, 0);
    const NEXT: EntityId = EntityId::new(44, 0);
    let mut rig = goal_rig(
        "main first module:end_m01aa\nmain second journal:syn_q>=10 @direct:m_other @kill:syn_hound*\nmain third gameend\n",
    );
    tagged_creature(&mut rig, NEXT, "syn_hound02");
    rig.add(BAG, EntityKind::Placeable, Some(true));
    let mut bag = chest_affordance(BAG);
    bag.open = Some(true);
    bag.in_range = true;
    bag.distance_mm = 500;
    let opened = [CoreEvent::InteractionCompleted {
        tick: Tick(10),
        action: ActionId(4),
        actor: rig.player,
        target: BAG,
        act: DefaultAction::OpenContainer,
        effect: InteractEffect::ContainerOpened,
        approach_ticks: 0,
        hooks: Vec::new(),
    }];
    let q = results(rig.player, vec![bag]);
    let dec = rig.step(10, &opened, &q);
    assert!(
        matches!(dec.commands[..], [CoreCommand::TakeAll { container, .. }] if container == BAG),
        "{dec:?}"
    );
    // (route-v159) Its lid is closed first, as a player's screen does.
    let dec = rig.step(11, &[], &q);
    assert!(
        matches!(dec.commands[..], [CoreCommand::CloseContainer { container, .. }] if container == BAG),
        "{dec:?}"
    );
    let dec = rig.step(12, &[], &q);
    assert_eq!(dec.reasons[0].code, "goal_hint_kill", "{dec:?}");
}

/// (route-v159) A container whose take was refused stays open for the next
/// try: it is not closed.
#[test]
fn a_container_whose_take_was_refused_is_not_closed() {
    const BOX: EntityId = EntityId::new(43, 0);
    let mut rig = Rig::new();
    rig.add(BOX, EntityKind::Placeable, Some(true));
    let mut aff = chest_affordance(BOX);
    aff.open = Some(true);
    aff.in_range = true;
    aff.distance_mm = 500;
    let q = results(rig.player, vec![aff]);
    let dec = rig.step(10, &[], &q);
    assert!(
        matches!(dec.commands[..], [CoreCommand::TakeAll { .. }]),
        "{dec:?}"
    );
    let refused = CoreEvent::CommandResult {
        tick: Tick(11),
        id: CommandId(11),
        outcome: CommandOutcome::Rejected(RejectReason::CannotTake(TakeRefusal::OutOfRange)),
    };
    let dec = rig.step(11, &[refused], &q);
    assert!(
        !matches!(dec.commands[..], [CoreCommand::CloseContainer { .. }]),
        "{dec:?}"
    );
}

/// (route-v138) A container that was dealt with and opens with something in it is
/// emptied all the same; an empty one is not.
#[test]
fn what_opens_with_something_in_it_is_still_to_be_emptied() {
    const BAG: EntityId = EntityId::new(43, 0);
    for (items, taken) in [(vec![pack_item(70, &[])], true), (Vec::new(), false)] {
        let mut rig = goal_rig(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 @direct:m_other\nmain third gameend\n",
        );
        rig.add(BAG, EntityKind::Placeable, Some(true));
        let mut bag = chest_affordance(BAG);
        bag.open = Some(true);
        bag.in_range = true;
        bag.distance_mm = 500;
        let player = rig.player;
        let done = |tick: u64| CoreEvent::InteractionCompleted {
            tick: Tick(tick),
            action: ActionId(tick),
            actor: player,
            target: BAG,
            act: DefaultAction::OpenContainer,
            effect: InteractEffect::ContainerOpened,
            approach_ticks: 0,
            hooks: Vec::new(),
        };
        let q = results(rig.player, vec![bag]);
        let takes = |dec: &Decision| matches!(dec.commands[..], [CoreCommand::TakeAll { container, .. }] if container == BAG);
        // Dealt with once.
        assert!(takes(&rig.step(10, &[done(10)], &q)));
        assert!(!takes(&rig.step(11, &[done(11)], &q)));
        let opened = CoreEvent::ContainerOpened {
            tick: Tick(20),
            container: BAG,
            actor: player,
            reopened: false,
            items,
        };
        let dec = rig.step(20, &[opened, done(20)], &q);
        assert_eq!(takes(&dec), taken, "{dec:?}");
    }
}

/// (route-v139) A take that came when the leader had been walked off is made
/// again; one that is refused time after time is given up.
#[test]
fn a_take_refused_for_the_distance_is_made_again() {
    const BOX: EntityId = EntityId::new(43, 0);
    let mut rig = Rig::new();
    rig.add(BOX, EntityKind::Placeable, Some(true));
    let mut aff = chest_affordance(BOX);
    aff.open = Some(true);
    aff.in_range = true;
    aff.distance_mm = 500;
    let q = results(rig.player, vec![aff]);
    let takes = |dec: &Decision| matches!(dec.commands[..], [CoreCommand::TakeAll { container, .. }] if container == BOX);
    let refused = |tick: u64| CoreEvent::CommandResult {
        tick: Tick(tick),
        id: CommandId(tick),
        outcome: CommandOutcome::Rejected(RejectReason::CannotTake(TakeRefusal::OutOfRange)),
    };
    let dec = rig.step(10, &[], &q);
    assert!(takes(&dec), "{dec:?}");
    let mut again = 0;
    for tick in 11..400 {
        if takes(&rig.step(tick, &[refused(tick)], &q)) {
            again += 1;
        }
    }
    assert!((1..=8).contains(&again), "{again}");
}

/// `q` with one level waiting for the leader.
fn with_a_level_waiting(mut q: Vec<QueryResult>) -> Vec<QueryResult> {
    for r in &mut q {
        if let QueryResult::CharacterStatus(Some(s)) = r {
            s.pending_level = Some(2);
        }
    }
    q
}

/// (route-v109) A level that waits is spent before the party rests.
#[test]
fn a_waiting_level_is_spent_before_the_rest() {
    let (mut rig, q) = wait_rig();
    let q = with_a_level_waiting(q);
    let dec = rig.step(10, &[], &q);
    assert_eq!(
        dec.queries,
        vec![Query::DefaultLevelUpChoices { actor: rig.player }],
        "{dec:?}"
    );
}

/// (route-v109) Levels that are taken do not count as tries: one who joins
/// late takes all of theirs.
#[test]
fn a_late_companion_takes_every_level_that_waits() {
    let mut rig = Rig::new();
    let q = with_a_level_waiting(results(rig.player, Vec::new()));
    let choices = LevelUpChoices {
        class: Some(2),
        fill_automatic: true,
        ..LevelUpChoices::default()
    };
    let gained = CoreEvent::LevelGained {
        tick: Tick(0),
        creature: rig.player,
        class: 2,
        class_level: 2,
        level: 2,
        hit_points: 5,
        max_hit_points: 50,
        force_points: 0,
        attack_bonus: 1,
        saves: [0, 0, 0],
        skill_points: 1,
        skills: Vec::new(),
        feat_picks: [0, 0],
        feats: Vec::new(),
        power_picks: 0,
        powers: Vec::new(),
        automatic: false,
        abilities: Vec::new(),
    };
    for tick in 0..13 {
        let events = if tick == 0 {
            vec![]
        } else {
            vec![gained.clone()]
        };
        let dec = rig.step(tick, &events, &q);
        assert_eq!(
            dec.queries,
            vec![Query::DefaultLevelUpChoices { actor: rig.player }],
            "level {tick}: {dec:?}"
        );
        let answer = vec![QueryResult::DefaultLevelUpChoices(Ok(choices.clone()))];
        let dec = rig.step(tick, &[], &answer);
        assert_eq!(dec.reasons[0].code, "level_up", "level {tick}");
    }
}

/// (route-v110) A locked door with Security refused for want of its key, and
/// Bash open to the leader.
fn key_door_affordance(door: EntityId) -> Affordance {
    let mut aff = with_bash(locked_door_affordance(door));
    aff.extra.push(cotoroid_protocol::ExtraAction {
        action: cotoroid_protocol::ObjectAction::Security,
        unavailable: Some(RejectReason::CannotUnlock(
            cotoroid_protocol::LockRefusal::KeyRequired,
        )),
    });
    aff
}

/// (route-v110) A lock that needs its key is nobody's to pick: the better
/// lockpicker does not take the lead, and the leader breaks the door.
#[test]
fn a_lock_that_needs_its_key_is_left_to_the_leaders_blows() {
    let (mut rig, member) = two_member_rig();
    let door = EntityId::new(9, 0);
    rig.add(door, EntityKind::Door, Some(false));
    let mut q = results(rig.player, vec![key_door_affordance(door)]);
    let mut better = status(member, None);
    if let QueryResult::CharacterStatus(Some(view)) = &mut better {
        view.skills.insert(6, 9);
    }
    q.push(better);
    let mut codes = Vec::new();
    for tick in 10..20 {
        let dec = rig.step(tick, &[], &q);
        codes.push(dec.reasons[0].code.clone());
        if is_bash(&dec, door) {
            return;
        }
    }
    panic!("never bashed: {codes:?}");
}

/// (route-v110) Orders whose blows wear the door down are not counted: each is
/// cut short by a line here, and the door still falls.
#[test]
fn a_bash_that_wears_the_door_down_is_ordered_past_the_cap() {
    let (mut rig, locked, side) = two_door_rig();
    let q = results(
        rig.player,
        vec![
            with_bash(far_door_affordance(locked, true)),
            far_door_affordance(side, false),
        ],
    );
    let mut bashes = 0;
    let mut events = Vec::new();
    for tick in 10..80 {
        let dec = rig.step(tick, &events, &q);
        events.clear();
        if is_bash(&dec, locked) {
            bashes += 1;
            events.push(blow(&rig, tick, locked, 3));
        }
    }
    assert!(bashes > BASH_ORDERS + 4, "only {bashes} orders");
}

/// (route-v111) A party that waits to recover stands: the leader's walk from
/// before is ended, once.
#[test]
fn a_wait_for_hit_points_ends_the_walk_under_way() {
    let (mut rig, q) = wait_rig();
    rig.snapshot.entities[0].target = Some(Position::new(30_000, 0, 0));
    let here = rig.snapshot.entities[0].position;
    let dec = rig.step(8, &[], &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
    assert_eq!(
        dec.commands,
        vec![CoreCommand::MoveIntent {
            entity: rig.player,
            target: here
        }]
    );
    rig.snapshot.entities[0].target = None;
    let dec = rig.step(9, &[], &q);
    assert!(waits_for_regeneration(&dec), "{dec:?}");
    assert!(dec.commands.is_empty(), "{dec:?}");
}

/// (route-v112) A party that waits for hit points spends full Force points on
/// a heal; with few left it waits on, and they come back.
#[test]
fn full_force_points_heal_a_party_that_waits() {
    let cast_with = |points: i32| {
        let (mut rig, _) = wait_rig();
        let seen = [
            classic_refusal(),
            effect_of(5, cotoroid_protocol::EffectKind::Heal, rig.player),
        ];
        // 80 of 100: over the share a rest without the word heals at.
        let mut answers = vec![
            hurt_status(rig.player, 80, 100),
            QueryResult::Affordances(Vec::new()),
            QueryResult::Inventory(Vec::new()),
            QueryResult::Journal(Vec::new()),
        ];
        let sheet = force_sheet(rig.player, points, 100);
        answers.push(QueryResult::CharacterSheet(Some(sheet)));
        let mut with_list = answers.clone();
        with_list.push(QueryResult::Powers(vec![power(5, 10, false)]));
        let _ = rig.step(9, &seen, &[]);
        // The tick that reads the list may cast already.
        cast_of(&rig.step(9, &seen, &with_list))
            .or_else(|| (10..40).find_map(|t| cast_of(&rig.step(t, &[], &answers))))
    };
    assert!(cast_with(95).is_some(), "points to spare");
    assert_eq!(cast_with(50), None, "they come back first");
}

/// (route-v119) An idle foe farther off than the wait minds does not keep the
/// party from healing either.
#[test]
fn a_waiting_party_heals_with_an_idle_foe_afar() {
    let cast_with = |distance_mm: u64| {
        let (mut rig, foe, _) = wait_rig_with_foe(distance_mm);
        let seen = [
            classic_refusal(),
            effect_of(5, cotoroid_protocol::EffectKind::Heal, rig.player),
        ];
        let mut answers = vec![
            hurt_status(rig.player, 80, 100),
            QueryResult::Affordances(vec![creature_affordance(foe, distance_mm, true, true)]),
            QueryResult::Inventory(Vec::new()),
            QueryResult::Journal(Vec::new()),
        ];
        let sheet = force_sheet(rig.player, 95, 100);
        answers.push(QueryResult::CharacterSheet(Some(sheet)));
        let mut with_list = answers.clone();
        with_list.push(QueryResult::Powers(vec![power(5, 10, false)]));
        let _ = rig.step(9, &seen, &[]);
        cast_of(&rig.step(9, &seen, &with_list))
            .or_else(|| (10..40).find_map(|t| cast_of(&rig.step(t, &[], &answers))))
    };
    assert!(cast_with(20_000).is_some());
    assert_eq!(cast_with(12_000), None, "one near is fought");
}

/// (route-v113) A leader whose fight starts with empty hands takes the pack's
/// best weapon there and then.
#[test]
fn empty_hands_in_a_fight_take_the_best_weapon_of_the_pack() {
    const SWORD: ItemId = ItemId(77);
    let (mut rig, foe) = foe_rig(3_000);
    for e in &mut rig.snapshot.entities {
        e.in_combat = true;
    }
    let mut q = fight_results(
        &rig,
        foe,
        25,
        3_000,
        vec![weapon_item(PISTOL), weapon_item(SWORD)],
        Vec::new(),
    );
    // Clothes and nothing in hand.
    for r in &mut q {
        if let QueryResult::Equipment(worn) = r {
            *worn = vec![worn_clothes("clothes")];
        }
    }
    let ask = rig.step(2, &[], &q);
    assert_eq!(ask.reasons[0].code, "query_weapon_options", "{ask:?}");
    let dec = rig.step(
        2,
        &[],
        &[weapon_options(PISTOL, 1), weapon_options(SWORD, 4)],
    );
    let dec = if dec.commands.is_empty() {
        rig.step(3, &[], &q)
    } else {
        dec
    };
    assert_eq!(dec.reasons[0].code, "equip_weapon_in_fight", "{dec:?}");
    assert_eq!(equip_actor(&dec), Some((rig.player, SWORD, 4)), "{dec:?}");
}

/// (route-v113) A container the leader finds no way to time after time is left
/// for good, though each change in the world offers it again.
#[test]
fn a_container_out_of_reach_three_times_is_left_for_good() {
    let mut rig = Rig::new();
    let chest = EntityId::new(17, 0);
    let door = EntityId::new(31, 0);
    rig.add(chest, EntityKind::Placeable, Some(false));
    rig.add(door, EntityKind::Door, Some(false));
    let q = results(rig.player, vec![chest_affordance(chest)]);
    let mut opened = 0;
    let mut events = Vec::new();
    for round in 0..8u64 {
        let tick = 10_000 * (round + 1);
        // The door opens or shuts: another world.
        let open = round % 2 == 0;
        for e in &mut rig.snapshot.entities {
            if e.id == door {
                e.open = Some(open);
            }
        }
        // And a thing more or less in the pack, so no state comes twice.
        events.push(CoreEvent::OpenStateChanged {
            tick: Tick(tick),
            entity: door,
            open,
            by: None,
        });
        let dec = rig.step(tick, &events, &q);
        events.clear();
        if dec.reasons.iter().any(|r| r.code == "open_container") {
            opened += 1;
            events.push(unreachable(tick + 1, rig.player, chest));
        }
        // Another module door state, unseen before.
        let extra = EntityId::new(40 + u32::try_from(round).unwrap_or(0), 0);
        rig.add(extra, EntityKind::Door, Some(true));
    }
    assert_eq!(opened, 3);
}

/// (route-v114) Two triggers share the tag of a `@go` hint: the second is
/// walked into once the first is done.
#[test]
fn a_go_hint_takes_each_trigger_of_its_tag_in_turn() {
    let (mut rig, trigger, _) = go_rig();
    let second = EntityId::new(71, 0);
    let mut twin = rig
        .module
        .entities
        .iter()
        .find(|e| e.id == trigger)
        .cloned()
        .expect("the trigger");
    twin.id = second;
    rig.module.entities.push(twin);
    let mut polygon = rig
        .module
        .polygons
        .iter()
        .find(|p| p.entity == trigger)
        .cloned()
        .expect("its polygon");
    polygon.entity = second;
    rig.module.polygons.push(polygon);
    let q = results(rig.player, Vec::new());
    let goes = |d: &Decision| d.goal.as_ref().and_then(|g| g.entity_id);
    assert_eq!(goes(&rig.step(10, &[], &q)), Some(trigger));
    // Given up on after its walk time: the other one is next.
    rig.snapshot.entities[0].target = Some(Position::new(21_000, 1_000, 0));
    let _ = rig.step(10 + 3_000, &[], &q);
    rig.snapshot.entities[0].target = None;
    assert_eq!(goes(&rig.step(10 + 3_010, &[], &q)), Some(second));
}

/// (route-v115) A hurt leader whose item of the round is spent throws no
/// grenade: the next item is the heal.
#[test]
fn no_grenade_is_thrown_while_a_heal_waits_for_its_round() {
    let (mut rig, mut q) =
        grenade_rig(&[(8, 10000, 0), (9, 11000, 1000), (10, 10500, -1200)], true);
    for e in &mut rig.snapshot.entities {
        e.in_combat = true;
    }
    let heal = heal_results(rig.player, 10, 100, 3);
    q[0] = heal[0].clone();
    let QueryResult::Inventory(medpacs) = heal[2].clone() else {
        panic!("the pack");
    };
    for r in &mut q {
        if let QueryResult::Inventory(pack) = r {
            pack.extend(medpacs.clone());
        }
    }
    q.push(heal[4].clone());
    // The throw of the round before.
    let used = [CoreEvent::ItemUsed {
        tick: Tick(200),
        action: ActId(1),
        actor: rig.player,
        item: GRENADE,
        base_item: 25,
        spell: 1,
        target: None,
        charges_left: 0,
        stack_left: 2,
        consumed: false,
    }];
    let first = rig.step(200, &used, &q);
    assert_eq!(thrown_at(&first), None, "{first:?}");
    for tick in (210..380).step_by(10) {
        let dec = rig.step(tick, &[], &q);
        assert_eq!(thrown_at(&dec), None, "{tick}: {dec:?}");
    }
    assert!(healed(&rig.step(380, &[], &q)));
}

/// (route-v124) An airlock's console opens one door and shuts the other: once
/// the doors changed, the plan's walk is tried before the console is worked
/// again. With the doors as they were, the console gets its second try.
#[test]
fn a_console_that_moved_a_door_is_followed_by_the_walk() {
    const CONSOLE: EntityId = EntityId::new(32, 0);
    const DOOR: EntityId = EntityId::new(33, 0);
    let second = |moves_the_door: bool| {
        let (mut rig, trigger, _) = go_rig_of(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 @use:syn_console @go:Syn_Spawn\nmain third gameend\n",
        );
        rig.module.entities.push(EntityDescriptor {
            id: CONSOLE,
            kind: EntityKind::Placeable,
            tag: Some("syn_console".to_string()),
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: None,
        });
        rig.add(CONSOLE, EntityKind::Placeable, None);
        rig.add(DOOR, EntityKind::Door, Some(false));
        let q = results(
            rig.player,
            vec![Affordance {
                target: CONSOLE,
                kind: EntityKind::Placeable,
                action: Some(DefaultAction::Use),
                distance_mm: 1_000,
                in_range: true,
                line_of_sight: Some(true),
                hostile: None,
                open: None,
                locked: None,
                unavailable: None,
                extra: Vec::new(),
            }],
        );
        let first = rig.step(10, &[], &q);
        assert!(goal_order(&first, CONSOLE), "{first:?}");
        if moves_the_door {
            let door = rig.snapshot.entities.iter_mut().find(|e| e.id == DOOR);
            door.expect("the door").open = Some(true);
        }
        let used = vec![CoreEvent::InteractionCompleted {
            tick: Tick(20),
            action: ActionId(20),
            actor: rig.player,
            target: CONSOLE,
            act: DefaultAction::Use,
            effect: cotoroid_protocol::InteractEffect::Used,
            approach_ticks: 0,
            hooks: Vec::new(),
        }];
        let next = rig.step(20, &used, &q);
        (next.goal.and_then(|g| g.entity_id), trigger)
    };
    let (got, trigger) = second(true);
    assert_eq!(got, Some(trigger), "through the door that opened");
    assert_eq!(second(false).0, Some(CONSOLE), "nothing moved: once more");
}

/// A module with a way out 20 m off and a plain zone 10 m off, and a plan whose
/// first step works in it by `word`.
fn module_to_finish(word: &str) -> Rig {
    let mut rig = goal_rig(&format!(
        "side fin dead:syn_never {word}\nmain next module:m_x\nmain last gameend\n"
    ));
    let here = rig.graph.node(NodeKind::Module, "module:end_m01aa");
    let there = rig.graph.node(NodeKind::Module, "module:m_x");
    let tr = rig
        .graph
        .node(NodeKind::Transition, "transition:end_m01aa/trigger#3");
    rig.graph.edge(here, EdgeKind::Contains, tr, "");
    rig.graph.edge(tr, EdgeKind::Leads, there, "");
    for (id, git, x) in [(30, 3, 20_000), (31, 4, 10_000)] {
        let trigger = EntityId::new(id, 0);
        rig.module.entities.push(EntityDescriptor {
            id: trigger,
            kind: EntityKind::Trigger,
            tag: Some(format!("syn_tr{git}")),
            template: None,
            model: None,
            head: None,
            git_index: Some(git),
            sound_audio: None,
        });
        rig.add(trigger, EntityKind::Trigger, None);
        rig.module.polygons.push(PolygonView {
            entity: trigger,
            points: vec![
                Position::new(x, 0, 0),
                Position::new(x + 2_000, 0, 0),
                Position::new(x + 2_000, 2_000, 0),
                Position::new(x, 2_000, 0),
            ],
        });
    }
    rig
}

fn walks_to(dec: &Decision) -> Option<i64> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::MoveIntent { target, .. } => Some(target.x_mm),
        _ => None,
    })
}

/// (route-v153) A module to finish has its zones entered and is not left by its
/// way out; with nothing left to do for a while it is finished, and the next
/// step takes the party on.
#[test]
fn a_module_to_finish_is_left_only_when_nothing_is_left() {
    let run = |word: &str| {
        let mut rig = module_to_finish(word);
        let q = results(rig.player, Vec::new());
        let mut went = Vec::new();
        let mut done_at = None;
        for tick in 10..6_000 {
            let dec = rig.step(tick, &[], &q);
            if let Some(x) = walks_to(&dec) {
                let out = x >= 20_000;
                if went.last().is_none_or(|(_, o)| *o != out) {
                    went.push((tick, out));
                }
                // The leader gets where it was sent.
                let player = rig.player;
                for e in &mut rig.snapshot.entities {
                    if e.id == player {
                        e.position = Position::new(x, 1_000, 0);
                    }
                }
            }
            if done_at.is_none()
                && dec
                    .reasons
                    .iter()
                    .any(|r| r.code == "goal_changed" && r.explanation.contains("next"))
            {
                done_at = Some(tick);
            }
        }
        (went, done_at)
    };
    let (went, done_at) = run("@clear:end_m01aa");
    let done_at = done_at.expect("the module is finished");
    assert!(!went[0].1, "the zone comes first: {went:?}");
    assert!(
        went.iter().all(|(t, out)| !out || *t >= done_at),
        "not out before it is finished: {went:?}, {done_at}"
    );
    assert!(went.iter().any(|(_, out)| *out), "then out: {went:?}");
}

/// (route-v154) A side step keeps the party in its module too, and is given up
/// when nothing is left to do there, long before its time is up. A main step
/// does not: what it waits for may be elsewhere.
#[test]
fn a_side_step_is_not_walked_away_from() {
    let out_at = |plan: &str| {
        let mut rig = module_to_finish("@clear:end_m01aa");
        let plan = cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan");
        rig.policy = RoutePolicy::new("end_m01ab").with_goals(plan);
        let q = results(rig.player, Vec::new());
        (10..14_000).find(|tick| {
            let dec = rig.step(*tick, &[], &q);
            let to = walks_to(&dec);
            if let Some(x) = to {
                let player = rig.player;
                for e in &mut rig.snapshot.entities {
                    if e.id == player {
                        e.position = Position::new(x, 1_000, 0);
                    }
                }
            }
            to.is_some_and(|x| x >= 20_000)
        })
    };
    let rest = "main next module:m_x\nmain last gameend\n";
    let side = out_at(&format!("side s dead:syn_never @at:end_m01aa\n{rest}"));
    let side = side.expect("the step is given up and the party goes on");
    assert!((1_200..5_000).contains(&side), "{side}");
    let main = out_at(&format!("main s dead:syn_never @at:end_m01aa\n{rest}"));
    assert!(main.is_some_and(|t| t < 1_000), "{main:?}");
}

/// (route-v179) A door that stands in a way out is left alone as well; one
/// elsewhere is opened.
#[test]
fn a_door_in_a_way_out_is_no_errand_of_a_side_step() {
    for (x_mm, opened) in [(5_000, true), (22_500, false)] {
        let mut rig = module_to_finish("@clear:end_m01aa");
        let door = EntityId::new(40, 0);
        rig.module.entities.push(door_descriptor(door, 9));
        rig.add(door, EntityKind::Door, Some(false));
        for e in &mut rig.snapshot.entities {
            if e.id == door {
                e.position = Position::new(x_mm, 1_000, 0);
            }
        }
        let here = rig.graph.find("module:end_m01aa").expect("the module");
        let node = rig.graph.node(NodeKind::Object, "obj:end_m01aa/door#9");
        rig.graph.set_attr(node, "kind", "door");
        rig.graph.edge(here, EdgeKind::Contains, node, "");
        let q = results(rig.player, vec![near_door_affordance(door, 3_000)]);
        let touched = (10..200).any(|t| {
            let dec = rig.step(t, &[], &q);
            let hit = interacts_with(&dec, door);
            assert!(!hit || opened, "{t}: {:?}", dec.reasons);
            hit
        });
        assert_eq!(touched, opened, "at {x_mm}");
    }
}

/// (route-v180) A trigger with no exit of its own on the spot of a way out is
/// not gone to by a party that stays; one elsewhere is.
#[test]
fn a_trigger_on_a_way_out_is_not_explored_by_a_side_step() {
    for (x, gone_to) in [(5_000, true), (20_200, false)] {
        let mut rig = module_to_finish("@clear:end_m01aa");
        let twin = EntityId::new(41, 0);
        rig.add(twin, EntityKind::Trigger, None);
        rig.module.polygons.push(PolygonView {
            entity: twin,
            points: vec![
                Position::new(x, 0, 0),
                Position::new(x + 2_000, 0, 0),
                Position::new(x + 2_000, 2_000, 0),
                Position::new(x, 2_000, 0),
            ],
        });
        let q = results(rig.player, Vec::new());
        let went =
            (10..300).any(|t| walks_to(&rig.step(t, &[], &q)).is_some_and(|to| to == x + 1_000));
        assert_eq!(went, gone_to, "at {x}");
    }
}

fn experience(who: EntityId, tick: u64) -> CoreEvent {
    CoreEvent::ExperienceChanged {
        tick: Tick(tick),
        creature: who,
        experience: 100,
        change: 10,
        level_pending: false,
    }
}

/// (route-v155) A side step in whose module nothing new happens any more is
/// given up, though the bot still finds things to try there (doors the story
/// opens later and what is behind them).
#[test]
fn a_side_step_where_nothing_new_happens_is_given_up() {
    let mut rig = goal_rig(SIDE_PLAN);
    let q = results(rig.player, Vec::new());
    rig.step(5, &[], &q);
    rig.module.module = "syn_o1".to_string();
    rig.step(10, &[], &q);
    let earned = experience(rig.player, 2_000);
    rig.step(2_000, &[earned], &q);
    rig.step(4_699, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("s"));
    rig.step(4_700, &[], &q);
    assert_eq!(rig.policy.current_goal(), Some("b"));
}

/// (route-v155) In a module to finish the party joins a fight of others, also
/// one far off, and takes no stimulant for a fight nobody has with it. On any
/// other errand the fight is left to them.
#[test]
fn a_fight_of_others_is_joined_in_a_module_to_finish() {
    for (plan, joins) in [
        (
            "side fin dead:syn_never @clear:end_m01aa\nmain b module:m_x\n",
            true,
        ),
        ("main b module:m_x\n", false),
    ] {
        let (mut rig, ally, foe) = ally_rig();
        let plan = cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan");
        rig.policy = RoutePolicy::new("end_m01ab").with_goals(plan);
        for e in &mut rig.snapshot.entities {
            if e.id == foe || e.id == rig.player {
                e.in_combat = true;
            }
        }
        let q = results(
            rig.player,
            vec![
                talk_affordance(ally),
                creature_affordance(foe, 90_000, true, false),
            ],
        );
        // At once, not as the last thing left to do.
        let dec = rig.step(10, &[], &q);
        assert_eq!(has_attack(&dec), joins, "{dec:?}");
    }
}

// ---- route-v160: the best at the skill uses the console ---------------------

/// A console whose conversation checks Computer Use is used by the member with
/// the most ranks in it, though the plan does not name the skill; a console
/// that checks nothing is used by whoever leads.
#[test]
fn a_console_is_used_by_the_member_best_at_what_it_checks() {
    for checks in [true, false] {
        let mut rig = goal_rig(
            "main first module:end_m01aa\nmain second journal:syn_q>=10 @use:syn_console\nmain third gameend\n",
        );
        let (console, mate) = (EntityId::new(43, 0), EntityId::new(3, 0));
        let module = rig.module.module.clone();
        let object = rig
            .graph
            .node(NodeKind::Object, &format!("obj:{module}/placeable#4"));
        let talk = rig.graph.node(NodeKind::DialogueNode, "dlg:syn_menu");
        let e0 = rig.graph.node(NodeKind::DialogueNode, "dlg:syn_menu#e0");
        let r0 = rig.graph.node(NodeKind::DialogueNode, "dlg:syn_menu#r0");
        rig.graph
            .edge(object, EdgeKind::StartsDialogue, talk, "conversation");
        rig.graph.edge(talk, EdgeKind::Next, e0, "start");
        if checks {
            let check = rig.graph.node(NodeKind::Script, "script:scr_skill");
            rig.graph.set_attr(check, "reads_skills", "0");
            rig.graph.edge(e0, EdgeKind::Next, r0, "if scr_skill");
            rig.graph
                .edge(e0, EdgeKind::RunsScript, check, "condition link[0]");
        }
        rig.module.entities.push(EntityDescriptor {
            id: console,
            kind: EntityKind::Placeable,
            tag: Some("syn_console".to_string()),
            template: None,
            model: None,
            head: None,
            git_index: Some(4),
            sound_audio: None,
        });
        rig.add(console, EntityKind::Placeable, None);
        rig.add(mate, EntityKind::Creature, None);
        rig.snapshot.control.party.push(mate);
        let mut aff = chest_affordance(console);
        aff.action = Some(DefaultAction::Use);
        let mut q = results(rig.player, vec![aff.clone()]);
        q.insert(
            1,
            QueryResult::CharacterStatus(Some(CharacterStatusView {
                actor: mate,
                alive: true,
                current_hp: 50,
                max_hp: 50,
                pending_level: None,
                skills: BTreeMap::from([(0, 12)]),
                current_action: None,
            })),
        );
        let dec = rig.step(10, &[], &q);
        if checks {
            assert_eq!(new_leader(&dec), Some(mate), "{dec:?}");
            rig.snapshot.control.leader = Some(mate);
            let dec = rig.step(11, &[], &results(mate, vec![aff]));
            assert!(interacts_with(&dec, console), "{dec:?}");
        } else {
            assert!(interacts_with(&dec, console), "{dec:?}");
        }
    }
}

/// A leader in a fight under a plan that holds one medpac back, or one shield.
fn hold_rig(plan: &str) -> (Rig, EntityId, Vec<QueryResult>) {
    let (mut rig, foe, q) = arm_rig();
    rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"))
        .with_goals(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan"));
    (rig, foe, q)
}

/// (route-v185) The last of what the plan holds back stays in the pack while
/// another item heals, and is used on the step that may, or when it is all
/// there is.
#[test]
fn a_held_healing_item_waits_for_its_step() {
    const KIT: ItemId = ItemId(78);
    let used = |plan: &str, with_medpac: bool| {
        let (mut rig, _, mut q) = hold_rig(plan);
        let mut heal = heal_results(rig.player, 5, 100, 5);
        let mut kit = heal[4].clone();
        if let QueryResult::ItemOptions(Some(o)) = &mut kit {
            o.item = KIT;
            o.activation_power = Some(2);
        }
        if let QueryResult::Inventory(items) = &mut heal[2] {
            let mut it = items[0].clone();
            it.item = KIT;
            it.tag = "kit".to_string();
            it.stack = 1;
            if with_medpac {
                items.insert(0, it);
            } else {
                *items = vec![it];
            }
        }
        q[0] = heal[0].clone();
        q[2] = heal[2].clone();
        q.push(heal[4].clone());
        q.push(kit);
        q.push(arm_options(true, ItemUseCategory::HealingItem, None));
        (10..40).find_map(|t| {
            rig.step(t, &[], &q).commands.iter().find_map(|c| match c {
                CoreCommand::UseItem { item, .. } => Some(*item),
                _ => None,
            })
        })
    };
    let held = "hold kit:1\nmain a journal:syn_q>=10\nmain b gameend\n";
    let open = "hold kit:1\nmain a journal:syn_q>=10 @needs:reserve\nmain b gameend\n";
    assert_eq!(used(held, true), Some(MEDPAC));
    assert_eq!(used(open, true), Some(KIT));
    assert_eq!(used(held, false), Some(KIT), "nothing else heals");
}

/// (route-v185) A shield held back is put on at its step, before the leader
/// is hurt, and not in any other fight.
#[test]
fn a_held_shield_is_put_on_at_its_step() {
    const SHIELD: ItemId = ItemId(77);
    let puts_on = |plan: &str, hp: i32| {
        let (mut rig, foe, mut q) = hold_rig(plan);
        q[0] = hurt_status(rig.player, hp, 100);
        q[2] = QueryResult::Inventory(vec![pack_item(SHIELD.0, &[7, 8])]);
        q.push(arm_options(true, ItemUseCategory::HealingItem, None));
        q.push(hurt_status(foe, 200, 200));
        let mut shield = arm_options(false, ItemUseCategory::Other, Some(1));
        if let QueryResult::ItemOptions(Some(o)) = &mut shield {
            o.item = SHIELD;
            o.equipment = vec![EquipmentSlotOption {
                slot: 7,
                legal: true,
                comparison: None,
            }];
        }
        q.push(shield);
        (10..40).any(|t| {
            rig.step(t, &[], &q)
                .commands
                .iter()
                .any(|c| matches!(c, CoreCommand::Equip { item, slot: 7, .. } if *item == SHIELD))
        })
    };
    let held = "hold gear:1\nmain a journal:syn_q>=10\nmain b gameend\n";
    let open = "hold gear:1\nmain a journal:syn_q>=10 @needs:reserve\nmain b gameend\n";
    assert!(!puts_on(held, 50));
    assert!(puts_on(open, 100));
}

/// (route-v185) Under `@force:90` an unhurt leader waits for its Force points,
/// and no longer once it has them.
#[test]
fn a_leader_waits_for_its_force_points() {
    let waits = |plan: &str, points: i32| {
        let mut rig = chain_rig("m_a");
        rig.policy = RoutePolicy::for_scenario(&scenario_from_save("m_d"))
            .with_goals(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan"));
        let q = heal_results(rig.player, 100, 100, 5);
        (1..20).any(|n| {
            let mut full = q.clone();
            rig.step(n * 40, &[], &[]);
            full.push(QueryResult::CharacterSheet(Some(force_sheet(
                rig.player, points, 100,
            ))));
            waits_for_regeneration(&rig.step(n * 40, &[], &full))
        })
    };
    let plan = "main a journal:syn_q>=10 @force:90\nmain b gameend\n";
    assert!(waits(plan, 50));
    assert!(!waits(plan, 95));
    assert!(!waits("main a journal:syn_q>=10\nmain b gameend\n", 50));
}
