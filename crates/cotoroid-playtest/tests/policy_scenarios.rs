// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use cotoroid_content::plot::{EdgeKind, NodeKind, PlotGraph};
use cotoroid_core::World;
use cotoroid_playtest::{Observation, Policy, RoutePolicy, runner::synthetic_module_view};
use cotoroid_protocol::{
    Affordance, CharacterStatusView, ConversationId, CoreCommand, DefaultAction, DialogueKind,
    DialogueNodeId, DialoguePhase, DialogueText, DialogueView, EntityDescriptor, EntityId,
    EntityKind, EntityView, ExtraAction, Facing, ItemId, ItemOptionsView, ItemUseCategory,
    ItemView, LegalTargetKinds, LevelUpChoices, LockRefusal, ModuleView, ObjectAction, Position,
    QueryResult, QueueMode, RejectReason, ReplyView, ScriptObject, WorldSnapshot,
};

fn make_descriptor(
    id: EntityId,
    kind: EntityKind,
    tag: &str,
    template: &str,
    git_index: Option<u32>,
) -> EntityDescriptor {
    EntityDescriptor {
        id,
        kind,
        tag: Some(tag.to_string()),
        template: Some(template.to_string()),
        model: None,
        head: None,
        git_index,
        sound_audio: None,
    }
}

fn make_entity_view(id: EntityId, kind: EntityKind, open: Option<bool>) -> EntityView {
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

fn base_module_view(player: EntityId) -> ModuleView {
    let mut m = synthetic_module_view("end_m01aa");
    m.player = player;
    m.entities.push(make_descriptor(
        player,
        EntityKind::Creature,
        "player",
        "p_scout",
        None,
    ));
    m
}

fn base_snapshot(player: EntityId, party: Vec<EntityId>) -> WorldSnapshot {
    let world = World::synthetic(0);
    let mut snapshot = world.snapshot();
    // (route-v21) Companions already play Smart, so the one-time tactics order
    // does not come before the rule under test.
    snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
    snapshot.control.leader = Some(player);
    snapshot.control.party = party;
    snapshot.entities = vec![make_entity_view(player, EntityKind::Creature, None)];
    snapshot
}

#[test]
fn companion_switch_on_lock() {
    let player = EntityId::new(1, 0);
    let companion = EntityId::new(2, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        companion,
        EntityKind::Creature,
        "trask",
        "p_trask",
        Some(1),
    ));
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(2),
    ));

    let mut snapshot = base_snapshot(player, vec![player, companion]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    let player_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: Some(RejectReason::CannotUnlock(LockRefusal::Untrained)),
        }],
    };

    let comp_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: None,
        }],
    };

    let mut player_skills = BTreeMap::new();
    player_skills.insert(6, 0); // Security = 0
    let mut comp_skills = BTreeMap::new();
    comp_skills.insert(6, 6); // Security = 6

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: player_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![player_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: companion,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: comp_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![comp_aff]),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // Step 1: Normal interact first
    let dec1 = policy.decide(&obs);
    assert_eq!(
        dec1.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: door,
            queue: QueueMode::Replace,
        }]
    );

    // Step 2: Door remains locked; unskilled player switches leader to skilled companion
    let dec2 = policy.decide(&obs);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::SetLeader { actor: companion }]
    );
    assert_eq!(dec2.reasons[0].code, "switch_leader_for_lock");
}

#[test]
fn key_interaction_before_security() {
    let player = EntityId::new(1, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(1),
    ));

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    let player_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: None,
        }],
    };

    let mut player_skills = BTreeMap::new();
    player_skills.insert(6, 10);

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: player_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![player_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // First interaction must be normal Interact (triggers key and script hooks)
    let dec = policy.decide(&obs);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: door,
            queue: QueueMode::Replace,
        }]
    );
    assert_eq!(dec.reasons[0].code, "locked_first_interact");
}

/// (route-v83) A click on a locked door that was called off on the way is no
/// try of it: the door may open by its fail-to-open script. One that was
/// carried out is a try, and so are calls off without end.
#[test]
fn a_click_called_off_on_the_way_is_given_again() {
    let player = EntityId::new(1, 0);
    let door = EntityId::new(2, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");
    let graph = PlotGraph::new("test");
    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "locked_door",
        "locked_door",
        Some(1),
    ));
    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));
    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![Affordance {
            target: door,
            kind: EntityKind::Door,
            action: Some(DefaultAction::Open),
            distance_mm: 5_000,
            in_range: false,
            line_of_sight: Some(true),
            hostile: None,
            open: Some(false),
            locked: Some(true),
            unavailable: None,
            extra: Vec::new(),
        }]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let called_off = |tick: u64| {
        vec![cotoroid_protocol::CoreEvent::InteractionFailed {
            tick: cotoroid_protocol::Tick(tick),
            action: cotoroid_protocol::ActionId(1),
            actor: player,
            target: door,
            reason: cotoroid_protocol::InteractionFailure::Cancelled(
                cotoroid_protocol::CancelCause::Replaced,
            ),
        }]
    };
    let mut clicks = |tick: u64, events: &[cotoroid_protocol::CoreEvent]| {
        snapshot.tick = cotoroid_protocol::Tick(tick);
        let dec = policy.decide(&Observation {
            snapshot: &snapshot,
            events,
            module: &module,
            query_results: &query_results,
            graph: &graph,
        });
        dec.reasons
            .iter()
            .any(|r| r.code == "locked_first_interact")
    };
    assert!(clicks(10, &[]), "the first click");
    assert!(!clicks(11, &[]), "not given twice");
    for tick in [12, 13, 14] {
        assert!(clicks(tick, &called_off(tick)), "again at {tick}");
    }
    assert!(!clicks(15, &called_off(15)), "called off too often");
}

#[test]
fn untrained_security_refusal() {
    let player = EntityId::new(1, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(1),
    ));

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    let player_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: Some(RejectReason::CannotUnlock(LockRefusal::Untrained)),
        }],
    };

    let mut player_skills = BTreeMap::new();
    player_skills.insert(6, 0);

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: player_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![player_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // Step 1: Normal interact
    let _ = policy.decide(&obs);

    // Step 2: Untrained Security refused, cannot bash -> defers/waits without retrying Security
    let dec = policy.decide(&obs);
    assert_ne!(
        dec.commands,
        vec![CoreCommand::Security {
            actor: player,
            target: door,
            queue: QueueMode::Replace,
        }]
    );
    assert_eq!(dec.commands, vec![CoreCommand::Wait]);
}

#[test]
fn trained_leader_with_key_locked_door_tries_a_party_member() {
    let player = EntityId::new(1, 0);
    let companion = EntityId::new(2, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        companion,
        EntityKind::Creature,
        "trask",
        "p_trask",
        Some(1),
    ));
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(2),
    ));

    let mut snapshot = base_snapshot(player, vec![player, companion]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    // The player is trained, but Security is refused because the lock needs
    // its key; the companion has no ranks of its own to offer.
    let player_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: Some(RejectReason::CannotUnlock(LockRefusal::KeyRequired)),
        }],
    };
    let comp_aff = Affordance {
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: Some(RejectReason::CannotUnlock(LockRefusal::Untrained)),
        }],
        ..player_aff.clone()
    };

    let status = |actor, rank| {
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::from([(6, rank)]),
            current_action: None,
        }))
    };
    let query_results = vec![
        status(player, 4),
        QueryResult::Affordances(vec![player_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
        status(companion, 0),
        QueryResult::Affordances(vec![comp_aff]),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // Step 1: the leader's plain interaction.
    let dec1 = policy.decide(&obs);
    assert_eq!(dec1.reasons[0].code, "locked_first_interact");

    // Step 2: no Security or Bash option remains for the leader, so the
    // other party member takes its turn.
    let dec2 = policy.decide(&obs);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::SetLeader { actor: companion }]
    );
    assert_eq!(dec2.reasons[0].code, "switch_leader_for_interact");
}

#[test]
fn retry_budget_exhaustion_and_bash_fallback() {
    let player = EntityId::new(1, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(1),
    ));

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    let player_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![
            ExtraAction {
                action: ObjectAction::Security,
                unavailable: None,
            },
            ExtraAction {
                action: ObjectAction::Bash,
                unavailable: None,
            },
        ],
    };

    let mut player_skills = BTreeMap::new();
    player_skills.insert(6, 4);

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: player_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![player_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // Step 0: Normal interact
    let _ = policy.decide(&obs);

    // Steps 1, 2, 3: Security attempts
    for i in 1..=3 {
        let dec = policy.decide(&obs);
        assert_eq!(
            dec.commands,
            vec![CoreCommand::Security {
                actor: player,
                target: door,
                queue: QueueMode::Replace,
            }],
            "attempt {i}"
        );
    }

    // Step 4: Retry budget of 3 exhausted; falls back to Bash!
    let dec_bash = policy.decide(&obs);
    assert_eq!(
        dec_bash.commands,
        vec![CoreCommand::Bash {
            actor: player,
            target: door,
            queue: QueueMode::Replace,
        }]
    );
    assert_eq!(dec_bash.reasons[0].code, "bash_attempt");

    // Steps 5 to 7 (route-v50): a bash is cut short by a line or a fight, so
    // it is ordered again, up to four orders in all.
    for i in 2..=4 {
        let dec = policy.decide(&obs);
        assert_eq!(dec.reasons[0].code, "bash_attempt", "bash order {i}");
    }

    // Step 8: the bash budget is spent too; falls back to Wait/defer
    let dec_defer = policy.decide(&obs);
    assert_eq!(dec_defer.commands, vec![CoreCommand::Wait]);
}

#[test]
fn dialogue_traversal_shortest_graph_distance() {
    let player = EntityId::new(1, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");

    // Reply 1 leads to node A (distance 2 to dest)
    let r1_node = graph.node(NodeKind::DialogueNode, "dlg:test_dlg#r1");
    let intermediate = graph.node(NodeKind::DialogueNode, "test_step");
    graph.edge(r1_node, EdgeKind::Next, intermediate, "");
    graph.edge(intermediate, EdgeKind::Next, dest_node, "");

    // Reply 2 has no path to dest (distance u32::MAX)
    let _r2_node = graph.node(NodeKind::DialogueNode, "dlg:test_dlg#r2");

    let module = base_module_view(player);
    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot.dialogue = Some(DialogueView {
        conversation: ConversationId(1),
        kind: DialogueKind::Cinematic,
        owner: ScriptObject::Entity(player),
        speaker: Some(player),
        listener: None,
        node: DialogueNodeId(10),
        entry: 0,
        text: DialogueText::default(),
        voice_resref: None,
        lip_resrefs: Vec::new(),
        replies: vec![
            ReplyView {
                index: 0,
                reply: 2, // content reply 2 (no path)
                text: DialogueText::default(),
                exhausted: false,
            },
            ReplyView {
                index: 1,
                reply: 1, // content reply 1 (leads to dest)
                text: DialogueText::default(),
                exhausted: false,
            },
        ],
        phase: DialoguePhase::AwaitingReply,
        paused: false,
        skippable: true,
        staging: None,
        active_camera: None,
        hides_held_items: false,
        hides_head_gear: false,
    });

    let query_results = vec![QueryResult::DialogueIdentity(Some(
        cotoroid_protocol::DialogueIdentityView {
            resref: "test_dlg".to_string(),
            entry: 0,
            conversation_id: ConversationId(1),
        },
    ))];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    let dec = policy.decide(&obs);
    // Reply 1 is at offered index 1
    assert_eq!(
        dec.commands,
        vec![CoreCommand::SelectReply {
            actor: player,
            node: DialogueNodeId(10),
            reply: 1,
        }]
    );
    assert_eq!(dec.reasons[0].code, "select_dialogue_reply");
}

#[test]
fn emergency_healing_below_35_percent_hp() {
    let player = EntityId::new(1, 0);
    let medpac = ItemId(100);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let graph = PlotGraph::new("test");
    let module = base_module_view(player);
    let snapshot = base_snapshot(player, vec![player]);

    let mut query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 10, // 10/100 = 10% (< 35%)
            max_hp: 100,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![ItemView {
            item: medpac,
            base_item: 1,
            stack: 3,
            tag: "medpac".to_string(),
            equip_slots: 0,
            usable: true,
            text: cotoroid_protocol::ItemText::default(),
        }]),
        QueryResult::Journal(Vec::new()),
    ];

    {
        let obs1 = Observation {
            snapshot: &snapshot,
            events: &[],
            module: &module,
            query_results: &query_results,
            graph: &graph,
        };

        // Round 1: Item options not cached yet -> policy queries ItemOptions
        let dec1 = policy.decide(&obs1);
        assert_eq!(
            dec1.queries,
            vec![cotoroid_protocol::Query::ItemOptions {
                actor: player,
                item: medpac,
            }]
        );
    }

    // Round 2: ItemOptions returned indicating HealingItem
    query_results.push(QueryResult::ItemOptions(Some(ItemOptionsView {
        item: medpac,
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
        stack_size: 3,
        equipment: Vec::new(),
    })));

    let obs2 = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    let dec2 = policy.decide(&obs2);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::UseItem {
            actor: player,
            item: medpac,
            target: player,
            queue: QueueMode::Free,
        }]
    );
    assert_eq!(dec2.reasons[0].code, "emergency_heal");
}

#[test]
fn active_combat_attacks_nearest_living_hostile() {
    let player = EntityId::new(1, 0);
    let enemy_far = EntityId::new(20, 0);
    let enemy_near = EntityId::new(21, 0);
    let enemy_dead = EntityId::new(22, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let graph = PlotGraph::new("test");
    let module = base_module_view(player);
    let mut snapshot = base_snapshot(player, vec![player]);
    let mut ev_dead = make_entity_view(enemy_dead, EntityKind::Creature, None);
    ev_dead.dead = true;
    snapshot.entities.push(ev_dead);

    let aff_dead = Affordance {
        target: enemy_dead,
        kind: EntityKind::Creature,
        action: Some(DefaultAction::Attack),
        distance_mm: 1000,
        in_range: true,
        line_of_sight: Some(true),
        hostile: Some(true),
        open: None,
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    };

    let aff_far = Affordance {
        target: enemy_far,
        kind: EntityKind::Creature,
        action: Some(DefaultAction::Attack),
        distance_mm: 8000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: Some(true),
        open: None,
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    };

    let aff_near = Affordance {
        target: enemy_near,
        kind: EntityKind::Creature,
        action: Some(DefaultAction::Attack),
        distance_mm: 3000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: Some(true),
        open: None,
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    };

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 50,
            max_hp: 50,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![aff_dead, aff_far, aff_near]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    let dec = policy.decide(&obs);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::ModeAttack {
            actor: player,
            target: enemy_near,
            mode: cotoroid_protocol::AttackMode::RapidShot,
            queue: QueueMode::Replace,
        }]
    );
    assert_eq!(dec.reasons[0].code, "attack_nearest_hostile");
}

#[test]
fn level_up_pending_choices_applied() {
    let player = EntityId::new(1, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");
    let graph = PlotGraph::new("test");
    let module = base_module_view(player);
    let snapshot = base_snapshot(player, vec![player]);

    let choices = LevelUpChoices {
        class: Some(2),
        skills: vec![(0, 1), (6, 1)],
        feats: vec![5],
        powers: Vec::new(),
        fill_automatic: false,
        abilities: Vec::new(),
    };

    let mut query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 50,
            max_hp: 50,
            pending_level: Some(2),
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    {
        let obs1 = Observation {
            snapshot: &snapshot,
            events: &[],
            module: &module,
            query_results: &query_results,
            graph: &graph,
        };

        // Round 1: queries default choices
        let dec1 = policy.decide(&obs1);
        assert_eq!(
            dec1.queries,
            vec![cotoroid_protocol::Query::DefaultLevelUpChoices { actor: player }]
        );
    }

    // Round 2: receives choices, emits LevelUp
    query_results.push(QueryResult::DefaultLevelUpChoices(Ok(choices.clone())));
    let obs2 = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    let dec2 = policy.decide(&obs2);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::LevelUp {
            actor: player,
            choices,
        }]
    );
    assert_eq!(dec2.reasons[0].code, "level_up");
}

#[test]
fn dialogue_speaking_phase_waits_when_not_skippable() {
    let player = EntityId::new(1, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");
    let graph = PlotGraph::new("test");
    let module = base_module_view(player);

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot.dialogue = Some(DialogueView {
        conversation: ConversationId(1),
        kind: DialogueKind::Cinematic,
        owner: ScriptObject::Entity(player),
        speaker: Some(player),
        listener: None,
        node: DialogueNodeId(42),
        entry: 0,
        text: DialogueText::default(),
        voice_resref: None,
        lip_resrefs: Vec::new(),
        replies: vec![ReplyView {
            index: 0,
            reply: 1,
            text: DialogueText::default(),
            exhausted: false,
        }],
        phase: DialoguePhase::Speaking { ticks_left: 25 },
        paused: false,
        skippable: false,
        staging: None,
        active_camera: None,
        hides_held_items: false,
        hides_head_gear: false,
    });

    let query_results = vec![QueryResult::DialogueIdentity(Some(
        cotoroid_protocol::DialogueIdentityView {
            resref: "test_dlg".to_string(),
            entry: 0,
            conversation_id: ConversationId(1),
        },
    ))];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    let dec = policy.decide(&obs);
    assert_eq!(dec.commands, vec![CoreCommand::Wait]);
    assert_eq!(dec.reasons[0].code, "dialogue_wait_unskippable");
}

#[test]
fn equipment_priority_equips_weapon_and_armor() {
    let player = EntityId::new(1, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");
    let graph = PlotGraph::new("test");
    let module = base_module_view(player);
    let snapshot = base_snapshot(player, vec![player]);

    let weapon = ItemView {
        item: ItemId(101),
        base_item: 4,
        stack: 1,
        tag: "blaster_pistol".to_string(),
        equip_slots: 1 << 4, // right weapon slot 4
        usable: false,
        text: cotoroid_protocol::ItemText::default(),
    };
    let armor = ItemView {
        item: ItemId(102),
        base_item: 1,
        stack: 1,
        tag: "scout_clothing".to_string(),
        equip_slots: 1 << 1, // body slot 1
        usable: false,
        text: cotoroid_protocol::ItemText::default(),
    };

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![weapon.clone(), armor.clone()]),
        QueryResult::Equipment(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // First decides to equip weapon in slot 4
    let dec1 = policy.decide(&obs);
    assert_eq!(
        dec1.commands,
        vec![CoreCommand::Equip {
            actor: player,
            item: ItemId(101),
            slot: 4,
        }]
    );
    assert_eq!(dec1.reasons[0].code, "equip_weapon");

    // Once weapon is equipped, decides to equip armor in slot 1
    let query_results2 = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(vec![armor]),
        QueryResult::Equipment(vec![cotoroid_protocol::EquippedView {
            slot: 4,
            item: weapon,
        }]),
        QueryResult::Journal(Vec::new()),
    ];

    let obs2 = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results2,
        graph: &graph,
    };

    let dec2 = policy.decide(&obs2);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::Equip {
            actor: player,
            item: ItemId(102),
            slot: 1,
        }]
    );
    assert_eq!(dec2.reasons[0].code, "equip_armor");
}

#[test]
fn closed_door_in_line_of_sight_priority_over_distant_graph_candidate() {
    let player = EntityId::new(1, 0);
    let near_door = EntityId::new(10, 0);
    let far_door = EntityId::new(20, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");

    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let far_door_node = graph.node(NodeKind::Object, "transition:end_m01aa/door#8");
    graph.edge(far_door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        near_door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(1),
    ));
    module.entities.push(make_descriptor(
        far_door,
        EntityKind::Door,
        "door_exit",
        "door_exit",
        Some(8),
    ));

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(near_door, EntityKind::Door, Some(false)));
    snapshot
        .entities
        .push(make_entity_view(far_door, EntityKind::Door, Some(false)));

    let near_aff = Affordance {
        target: near_door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 3000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };

    let far_aff = Affordance {
        target: far_door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 50000,
        in_range: false,
        line_of_sight: Some(false),
        hostile: None,
        open: Some(false),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![near_aff, far_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    let dec = policy.decide(&obs);
    // Policy should choose to open the immediate closed door (near_door) in line of sight,
    // NOT MoveIntent to far_door (which is behind walls/doors)
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: near_door,
            queue: QueueMode::Replace,
        }]
    );
    assert_eq!(dec.reasons[0].code, "open_door");
}

#[test]
fn dialogue_reply_attempts_prioritize_unvisited_replies_to_prevent_loops() {
    let player = EntityId::new(1, 0);
    let npc = EntityId::new(2, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");

    let module = base_module_view(player);
    let graph = PlotGraph::new("test");

    let conv_id = ConversationId(1);
    let dlg_view = DialogueView {
        conversation: conv_id,
        kind: DialogueKind::Cinematic,
        owner: ScriptObject::Entity(npc),
        speaker: Some(npc),
        listener: Some(player),
        node: DialogueNodeId(10),
        entry: 5,
        text: DialogueText::default(),
        voice_resref: None,
        lip_resrefs: Vec::new(),
        replies: vec![
            ReplyView {
                index: 0,
                reply: 69,
                text: DialogueText::default(),
                exhausted: false,
            },
            ReplyView {
                index: 1,
                reply: 70,
                text: DialogueText::default(),
                exhausted: false,
            },
        ],
        phase: DialoguePhase::AwaitingReply,
        paused: false,
        skippable: true,
        staging: None,
        active_camera: None,
        hides_held_items: false,
        hides_head_gear: false,
    };

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot.dialogue = Some(dlg_view);

    let query_results = vec![QueryResult::DialogueIdentity(Some(
        cotoroid_protocol::DialogueIdentityView {
            conversation_id: conv_id,
            resref: "end_trask01".to_string(),
            entry: 5,
        },
    ))];

    let obs1 = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // First decision: both reply 69 and 70 have 0 attempts; reply 69 (index 0) has smaller reply id
    let dec1 = policy.decide(&obs1);
    assert_eq!(
        dec1.commands,
        vec![CoreCommand::SelectReply {
            actor: player,
            node: DialogueNodeId(10),
            reply: 0,
        }]
    );

    // Second decision on same offered replies: reply 69 has 1 attempt; reply 70 has 0 attempts
    // Policy must select reply 70 (offered index 1) to break potential dialogue loop
    let dec2 = policy.decide(&obs1);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::SelectReply {
            actor: player,
            node: DialogueNodeId(10),
            reply: 1,
        }]
    );
}

#[test]
fn container_open_container_action_detected_and_looted() {
    let player = EntityId::new(1, 0);
    let locker = EntityId::new(60, 0);
    let mut policy = RoutePolicy::new("tar_m02aa");

    let mut module = base_module_view(player);
    let graph = PlotGraph::new("test");

    module.entities.push(make_descriptor(
        locker,
        EntityKind::Placeable,
        "k_footlocker",
        "k_footlocker",
        Some(1),
    ));

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(locker, EntityKind::Placeable, Some(false)));

    // Placeable container with DefaultAction::OpenContainer
    let locker_aff = Affordance {
        target: locker,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::OpenContainer),
        distance_mm: 4500,
        in_range: false,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![locker_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // Closed container: policy must choose to interact/open it
    let dec = policy.decide(&obs);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: locker,
            queue: QueueMode::Replace,
        }]
    );
    assert_eq!(dec.reasons[0].code, "open_container");

    // Once open and in range: policy must choose TakeAll
    let open_in_range_aff = Affordance {
        target: locker,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::OpenContainer),
        distance_mm: 1500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(true),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };
    let query_results2 = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![open_in_range_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Equipment(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let obs2 = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results2,
        graph: &graph,
    };
    let dec2 = policy.decide(&obs2);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::TakeAll {
            actor: player,
            container: locker,
        }]
    );
    assert_eq!(dec2.reasons[0].code, "loot_container");
}

// ---- policy v7 ----------------------------------------

/// A refusal of the order the bot just gave must not be charged to an older
/// intent for another target. Seed 12 of the `--pc-skill 6:4` sweep stalled
/// because the refusal of a first interaction with a far, locked door was
/// charged to the pod placeable the bot had been sent to a tick before; the
/// placeable was then never tried again.
#[test]
fn a_refused_locked_door_order_is_not_charged_to_an_older_intent() {
    let player = EntityId::new(1, 0);
    let door = EntityId::new(3, 0);
    let pod = EntityId::new(4, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let pod_node = graph.node(NodeKind::Object, "end_m01aa:placeable:pod");
    graph.set_attr(pod_node, "tag", "pod");
    graph.edge(pod_node, EdgeKind::Leads, dest_node, "");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:far_door");
    graph.set_attr(door_node, "tag", "far_door");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        pod,
        EntityKind::Placeable,
        "pod",
        "pod",
        Some(1),
    ));
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "far_door",
        "far_door",
        Some(2),
    ));

    let door_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 80_000,
        in_range: false,
        line_of_sight: Some(false),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: Vec::new(),
    };
    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![door_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];

    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));
    snapshot
        .entities
        .push(make_entity_view(pod, EntityKind::Placeable, None));
    let step = |policy: &mut RoutePolicy,
                snapshot: &mut WorldSnapshot,
                tick: u64,
                events: &[cotoroid_protocol::CoreEvent]| {
        snapshot.tick = cotoroid_protocol::Tick(tick);
        let obs = Observation {
            snapshot,
            events,
            module: &module,
            query_results: &query_results,
            graph: &graph,
        };
        policy.decide(&obs)
    };

    // The pod comes first (it is on the way to the destination).
    let first = step(&mut policy, &mut snapshot, 10, &[]);
    assert_eq!(
        first.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: pod,
            queue: QueueMode::Replace,
        }]
    );

    // A tick later the pod is out of the candidates (its view is gone for a
    // moment) and the locked door is tried instead.
    let pod_view = snapshot.entities.pop();
    let second = step(&mut policy, &mut snapshot, 11, &[]);
    assert_eq!(second.reasons[0].code, "locked_first_interact");

    // The core refuses the door order. The pod is back in view.
    snapshot.entities.extend(pod_view);
    let refusal = [cotoroid_protocol::CoreEvent::CommandResult {
        tick: cotoroid_protocol::Tick(12),
        id: cotoroid_protocol::CommandId(2),
        outcome: cotoroid_protocol::CommandOutcome::Rejected(RejectReason::CannotInteract(
            cotoroid_protocol::Unavailable::NoAction,
        )),
    }];
    let third = step(&mut policy, &mut snapshot, 12, &refusal);
    assert_eq!(
        third.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: pod,
            queue: QueueMode::Replace,
        }],
        "the pod must be tried again, not written off: {:?}",
        third.reasons
    );
}

/// (route-v39) Two members who cannot pick the lock do not hand the lead
/// back and forth: the one that led and was untrained stays known as such.
#[test]
fn an_untrained_leader_is_not_handed_the_lead_back() {
    let player = EntityId::new(1, 0);
    let companion = EntityId::new(2, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        companion,
        EntityKind::Creature,
        "trask",
        "p_trask",
        Some(1),
    ));
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(2),
    ));

    let mut snapshot = base_snapshot(player, vec![player, companion]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    let player_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: Some(RejectReason::CannotUnlock(LockRefusal::Untrained)),
        }],
    };

    let comp_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: None,
        }],
    };

    let mut player_skills = BTreeMap::new();
    player_skills.insert(6, 0); // Security = 0
    let mut comp_skills = BTreeMap::new();
    comp_skills.insert(6, 6); // Security = 6

    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: player_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![player_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: companion,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: comp_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![comp_aff]),
    ];

    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };

    // Step 1: Normal interact first
    let dec1 = policy.decide(&obs);
    assert_eq!(
        dec1.commands,
        vec![CoreCommand::Interact {
            actor: player,
            target: door,
            queue: QueueMode::Replace,
        }]
    );

    // Step 2: Door remains locked; unskilled player switches leader to skilled companion
    let dec2 = policy.decide(&obs);
    assert_eq!(
        dec2.commands,
        vec![CoreCommand::SetLeader { actor: companion }]
    );
    assert_eq!(dec2.reasons[0].code, "switch_leader_for_lock");

    // Step 3: the companion leads and is untrained as well: the lead does
    // not go back to the player, who was untrained too.
    snapshot.control.leader = Some(companion);
    let untrained = |target| Affordance {
        target,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: vec![ExtraAction {
            action: ObjectAction::Security,
            unavailable: Some(RejectReason::CannotUnlock(LockRefusal::Untrained)),
        }],
    };
    let mut comp_skills = BTreeMap::new();
    comp_skills.insert(6, 6);
    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: companion,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: comp_skills,
            current_action: None,
        })),
        QueryResult::Affordances(vec![untrained(door)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let obs = Observation {
        snapshot: &snapshot,
        events: &[],
        module: &module,
        query_results: &query_results,
        graph: &graph,
    };
    for _ in 0..3 {
        let dec = policy.decide(&obs);
        assert!(
            !dec.commands
                .iter()
                .any(|c| matches!(c, CoreCommand::SetLeader { actor } if *actor == player)),
            "{:?}",
            dec.reasons
        );
    }
}

/// (route-v39) An order on a locked door that never ends (a walk that cannot
/// arrive) is held for a while, then the door is given up.
#[test]
fn an_order_on_a_locked_door_that_never_ends_is_given_up() {
    use cotoroid_protocol::{
        ActionId, ActionKind, ActionPhase, ActionTargetView, CurrentActionView,
    };
    let player = EntityId::new(1, 0);
    let door = EntityId::new(3, 0);

    let mut policy = RoutePolicy::new("tar_m02aa");
    let mut graph = PlotGraph::new("test");
    let dest_node = graph.node(NodeKind::Module, "module:tar_m02aa");
    let door_node = graph.node(NodeKind::Object, "end_m01aa:door:end_door01");
    graph.set_attr(door_node, "tag", "end_door01");
    graph.edge(door_node, EdgeKind::Leads, dest_node, "");

    let mut module = base_module_view(player);
    module.entities.push(make_descriptor(
        door,
        EntityKind::Door,
        "end_door01",
        "end_door01",
        Some(2),
    ));
    let mut snapshot = base_snapshot(player, vec![player]);
    snapshot
        .entities
        .push(make_entity_view(door, EntityKind::Door, Some(false)));

    let door_aff = Affordance {
        target: door,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 500,
        in_range: true,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(true),
        unavailable: None,
        extra: Vec::new(),
    };
    let query_results = vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: player,
            alive: true,
            current_hp: 30,
            max_hp: 30,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: Some(CurrentActionView {
                action_id: ActionId(7),
                kind: ActionKind::Interact,
                phase: ActionPhase::Approaching,
                target: Some(ActionTargetView::Entity(door)),
            }),
        })),
        QueryResult::Affordances(vec![door_aff]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    let mut step = |tick: u64| {
        snapshot.tick = cotoroid_protocol::Tick(tick);
        let obs = Observation {
            snapshot: &snapshot,
            events: &[],
            module: &module,
            query_results: &query_results,
            graph: &graph,
        };
        policy.decide(&obs)
    };

    let held = step(10);
    assert_eq!(held.reasons[0].code, "locked_action_committed");
    let still = step(600);
    assert_eq!(still.reasons[0].code, "locked_action_committed");
    let after = step(10 + 1_200);
    assert!(
        after
            .reasons
            .iter()
            .all(|r| r.code != "locked_action_committed"),
        "the door must be given up: {:?}",
        after.reasons
    );
}
