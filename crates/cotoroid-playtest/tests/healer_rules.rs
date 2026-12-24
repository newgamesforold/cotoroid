// SPDX-License-Identifier: GPL-3.0-or-later

//! Route-v26: going back to a healer, on synthetic observations.

use std::collections::BTreeMap;

use cotoroid_content::plot::{EdgeKind, NodeKind, PlotGraph};
use cotoroid_core::World;
use cotoroid_playtest::{
    Decision, Observation, Policy, RoutePolicy, runner::synthetic_module_view,
};
use cotoroid_protocol::{
    Affordance, CharacterStatusView, ConversationId, CoreCommand, CoreEvent, DefaultAction,
    DialogueIdentityView, DialogueKind, DialogueNodeId, DialoguePhase, DialogueText, DialogueView,
    EffectDuration, EffectKind, EntityDescriptor, EntityId, EntityKind, EntityView, Facing,
    ModuleView, Position, QueryResult, ReplyView, ScriptObject, Tick, WorldSnapshot,
};

const PLAYER: EntityId = EntityId::new(1, 0);
const HEALER: EntityId = EntityId::new(7, 0);

fn entity_view(id: EntityId, kind: EntityKind) -> EntityView {
    EntityView {
        id,
        kind,
        position: Position::new(0, 0, 0),
        facing: Facing(0),
        target: None,
        gait: None,
        dead: false,
        open: None,
        in_combat: false,
        right_weapon_model: None,
        left_weapon_model: None,
        combat_wield: 0,
    }
}

fn descriptor(id: EntityId, tag: &str, git_index: Option<u32>) -> EntityDescriptor {
    EntityDescriptor {
        id,
        kind: EntityKind::Creature,
        tag: Some(tag.to_string()),
        template: None,
        model: None,
        head: None,
        git_index,
        sound_audio: None,
    }
}

/// The module `m_a`: the player and, as creature 0 of the area's list, a
/// creature whose conversation runs a healing script after reply 7.
struct Rig {
    policy: RoutePolicy,
    graph: PlotGraph,
    module: ModuleView,
    snapshot: WorldSnapshot,
}

impl Rig {
    fn new() -> Self {
        let mut module = synthetic_module_view("m_a");
        module.player = PLAYER;
        module.entities.push(descriptor(PLAYER, "player", None));
        module
            .entities
            .push(descriptor(HEALER, "syn_healer", Some(0)));
        let mut snapshot = World::synthetic(0).snapshot();
        snapshot.control.leader = Some(PLAYER);
        snapshot.control.party = vec![PLAYER];
        snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
        snapshot.entities = vec![
            entity_view(PLAYER, EntityKind::Creature),
            entity_view(HEALER, EntityKind::Creature),
        ];
        let mut graph = PlotGraph::new("test");
        let m_a = graph.node(NodeKind::Module, "module:m_a");
        let healer = graph.node(NodeKind::Object, "obj:m_a/creature#0");
        graph.edge(m_a, EdgeKind::Contains, healer, "");
        let start = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e0");
        let r0 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r0");
        let r7 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r7");
        let e2 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#e2");
        let heal = graph.node(NodeKind::Script, "script:syn_heal");
        graph.set_attr(heal, "heals", "true");
        graph.edge(healer, EdgeKind::StartsDialogue, start, "");
        graph.edge(start, EdgeKind::Next, r0, "");
        graph.edge(start, EdgeKind::Next, r7, "");
        // Reply 9 is offered only when a condition script passed (route-v27).
        let r9 = graph.node(NodeKind::DialogueNode, "dlg:test_menu#r9");
        graph.edge(start, EdgeKind::Next, r9, "if syn_has_papers");
        graph.edge(r7, EdgeKind::Next, e2, "");
        graph.edge(e2, EdgeKind::RunsScript, heal, "action");
        Self {
            policy: RoutePolicy::new("m_d"),
            graph,
            module,
            snapshot,
        }
    }

    fn step(&mut self, tick: u64, events: &[CoreEvent], results: &[QueryResult]) -> Decision {
        self.snapshot.tick = Tick(tick);
        let obs = Observation {
            snapshot: &self.snapshot,
            events,
            module: &self.module,
            query_results: results,
            graph: &self.graph,
        };
        self.policy.decide(&obs)
    }
}

fn talk(target: EntityId, distance_mm: u64) -> Affordance {
    Affordance {
        target,
        kind: EntityKind::Creature,
        action: Some(DefaultAction::Talk),
        distance_mm,
        in_range: false,
        line_of_sight: Some(false),
        hostile: Some(false),
        open: None,
        locked: None,
        unavailable: None,
        extra: Vec::new(),
    }
}

/// The leader at `hp` of 100, the healer out of sight `distance_mm` away.
fn results(hp: i32) -> Vec<QueryResult> {
    vec![
        QueryResult::CharacterStatus(Some(CharacterStatusView {
            actor: PLAYER,
            alive: true,
            current_hp: hp,
            max_hp: 100,
            pending_level: None,
            skills: BTreeMap::new(),
            current_action: None,
        })),
        QueryResult::Affordances(vec![talk(HEALER, 12_000)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ]
}

fn visits_healer(dec: &Decision) -> bool {
    dec.reasons.iter().any(|r| r.code == "visit_healer")
        && dec
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == HEALER))
}

fn heal_event(tick: u64) -> CoreEvent {
    CoreEvent::EffectApplied {
        tick: Tick(tick),
        target: PLAYER,
        effect: 1,
        kind: EffectKind::Heal,
        values: vec![40],
        creator: Some(HEALER),
        spell: -1,
        duration: EffectDuration::Instant,
        expires: None,
    }
}

#[test]
fn a_hurt_party_goes_back_to_a_healer_out_of_sight() {
    let mut rig = Rig::new();
    let dec = rig.step(10, &[], &results(40));
    assert!(visits_healer(&dec), "{dec:?}");
}

#[test]
fn a_party_at_seventy_percent_or_more_does_not_go_to_the_healer() {
    let mut rig = Rig::new();
    let dec = rig.step(10, &[], &results(70));
    assert!(!visits_healer(&dec), "{dec:?}");
}

#[test]
fn a_healer_that_left_the_party_hurt_twice_is_left_alone_until_the_party_is_whole() {
    let mut rig = Rig::new();
    assert!(visits_healer(&rig.step(10, &[], &results(40))));
    assert!(visits_healer(&rig.step(20, &[], &results(40))));
    let third = rig.step(30, &[], &results(40));
    assert!(!visits_healer(&third), "{third:?}");

    // A heal that leaves the party hurt does not make it trusted again...
    let mut rig = Rig::new();
    assert!(visits_healer(&rig.step(10, &[], &results(40))));
    assert!(visits_healer(&rig.step(20, &[], &results(40))));
    assert!(!visits_healer(&rig.step(
        25,
        &[heal_event(25)],
        &results(50)
    )));
    // ...a party whole again does.
    assert!(!visits_healer(&rig.step(30, &[], &results(90))));
    assert!(visits_healer(&rig.step(40, &[], &results(40))));
}

fn menu(rig: &mut Rig, replies: &[u32]) {
    rig.snapshot.dialogue = Some(DialogueView {
        conversation: ConversationId(1),
        kind: DialogueKind::Computer,
        owner: ScriptObject::Entity(HEALER),
        speaker: Some(HEALER),
        listener: Some(PLAYER),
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
}

fn identity() -> Vec<QueryResult> {
    vec![QueryResult::DialogueIdentity(Some(DialogueIdentityView {
        resref: "test_menu".to_string(),
        entry: 0,
        conversation_id: ConversationId(1),
    }))]
}

fn chosen_offer(dec: &Decision) -> Option<u32> {
    dec.commands.iter().find_map(|c| match c {
        CoreCommand::SelectReply { reply, .. } => Some(*reply),
        _ => None,
    })
}

#[test]
fn at_a_healer_the_reply_that_leads_to_the_heal_is_taken() {
    let mut rig = Rig::new();
    assert!(visits_healer(&rig.step(10, &[], &results(40))));
    menu(&mut rig, &[0, 7]);
    let dec = rig.step(20, &[], &identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}

/// (route-v50) Among replies alike, one that ends the conversation comes after
/// one that goes on: give reply 0 a follow-on entry, so these tests still tell
/// the heal pull from the smallest-index tie-break.
fn keep_reply_zero_going(rig: &mut Rig) {
    let r0 = rig.graph.find("dlg:test_menu#r0").expect("reply 0");
    let more = rig.graph.node(NodeKind::DialogueNode, "dlg:test_menu#e4");
    rig.graph.edge(r0, EdgeKind::Next, more, "");
}

#[test]
fn without_a_visit_the_heal_reply_has_no_pull() {
    let mut rig = Rig::new();
    keep_reply_zero_going(&mut rig);
    menu(&mut rig, &[0, 7]);
    let dec = rig.step(20, &[], &identity());
    assert_eq!(chosen_offer(&dec), Some(0), "{dec:?}");
}

#[test]
fn once_the_heal_landed_the_conversation_stops_seeking_it() {
    let mut rig = Rig::new();
    keep_reply_zero_going(&mut rig);
    assert!(visits_healer(&rig.step(10, &[], &results(40))));
    menu(&mut rig, &[0, 7]);
    let dec = rig.step(20, &[heal_event(20)], &identity());
    assert_eq!(chosen_offer(&dec), Some(0), "{dec:?}");
}

const DOOR: EntityId = EntityId::new(11, 0);
const FOE: EntityId = EntityId::new(12, 0);

/// The rig moved to `m_b`, which has no healer and one door, to `m_a`.
fn trip_rig() -> Rig {
    let mut rig = Rig::new();
    rig.module.module = "m_b".to_string();
    rig.module.entities.retain(|e| e.id != HEALER);
    rig.module.entities.push(EntityDescriptor {
        id: DOOR,
        kind: EntityKind::Door,
        tag: None,
        template: None,
        model: None,
        head: None,
        git_index: Some(1),
        sound_audio: None,
    });
    rig.snapshot.entities.retain(|e| e.id != HEALER);
    let mut door = entity_view(DOOR, EntityKind::Door);
    door.open = Some(false);
    rig.snapshot.entities.push(door);
    let m_a = rig.graph.find("module:m_a").expect("m_a in the graph");
    let m_b = rig.graph.node(NodeKind::Module, "module:m_b");
    let back = rig.graph.node(NodeKind::Object, "obj:m_b/door#1");
    let back_tr = rig
        .graph
        .node(NodeKind::Transition, "transition:m_b/door#1");
    rig.graph.edge(m_b, EdgeKind::Contains, back, "");
    rig.graph.edge(back, EdgeKind::Transition, back_tr, "");
    rig.graph.edge(back_tr, EdgeKind::Leads, m_a, "");
    rig
}

fn trip_results(hp: i32) -> Vec<QueryResult> {
    let mut q = results(hp);
    q[1] = QueryResult::Affordances(vec![Affordance {
        target: DOOR,
        kind: EntityKind::Door,
        action: Some(DefaultAction::Open),
        distance_mm: 5_000,
        in_range: false,
        line_of_sight: Some(true),
        hostile: None,
        open: Some(false),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    }]);
    q
}

fn trips(dec: &Decision) -> bool {
    dec.reasons.iter().any(|r| r.code == "healer_trip")
        && dec
            .commands
            .iter()
            .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == DOOR))
}

#[test]
fn a_badly_hurt_party_walks_toward_a_healer_a_door_away() {
    let mut rig = trip_rig();
    let dec = rig.step(10, &[], &trip_results(30));
    assert!(trips(&dec), "{dec:?}");
}

/// A hostile creature standing `distance_mm` away out of sight, out of
/// any fight, in the trip rig.
fn with_hostile(rig: &mut Rig, q: &mut [QueryResult], distance_mm: u64) {
    rig.snapshot
        .entities
        .push(entity_view(FOE, EntityKind::Creature));
    if let QueryResult::Affordances(affs) = &mut q[1] {
        affs.push(Affordance {
            target: FOE,
            kind: EntityKind::Creature,
            action: Some(DefaultAction::Attack),
            distance_mm,
            in_range: false,
            line_of_sight: Some(false),
            hostile: Some(true),
            open: None,
            locked: None,
            unavailable: None,
            extra: Vec::new(),
        });
    }
}

/// (route-v47) A hostile far off and out of the fight does not keep a badly
/// hurt party from a healer (one always stood somewhere in a hostile base).
#[test]
fn a_far_hostile_out_of_the_fight_does_not_keep_the_party_from_a_healer() {
    let mut rig = trip_rig();
    let mut q = trip_results(30);
    with_hostile(&mut rig, &mut q, 45_000);
    let dec = rig.step(10, &[], &q);
    assert!(trips(&dec), "{dec:?}");
}

/// (route-v47) A hostile near the party still does.
#[test]
fn a_near_hostile_keeps_the_party_from_a_healer() {
    let mut rig = trip_rig();
    let mut q = trip_results(30);
    with_hostile(&mut rig, &mut q, 20_000);
    let dec = rig.step(10, &[], &q);
    assert!(!trips(&dec), "{dec:?}");
}

#[test]
fn no_trip_is_made_at_half_the_hit_points_or_more() {
    let mut rig = trip_rig();
    let dec = rig.step(10, &[], &trip_results(55));
    assert!(!trips(&dec), "{dec:?}");
}

#[test]
fn a_healer_module_where_no_healer_could_be_talked_to_is_no_trip_goal() {
    // In m_a the healer is dead: nobody to talk to there.
    let mut rig = Rig::new();
    rig.snapshot.entities[1].dead = true;
    let mut q = results(30);
    q[1] = QueryResult::Affordances(Vec::new());
    let first = rig.step(10, &[], &q);
    assert!(!visits_healer(&first), "{first:?}");
    // Then in m_b, one door from m_a: no trip back.
    let trip = trip_rig();
    rig.module = trip.module;
    rig.snapshot.entities = trip.snapshot.entities;
    rig.graph = trip.graph;
    let dec = rig.step(20, &[], &trip_results(30));
    assert!(!trips(&dec), "{dec:?}");
}

/// (route-v27) A reply the game offered only after checking something comes
/// before a plain one, the rest being alike.
#[test]
fn a_reply_behind_a_condition_is_tried_before_a_plain_one() {
    let mut rig = Rig::new();
    menu(&mut rig, &[0, 9]);
    let dec = rig.step(20, &[], &identity());
    assert_eq!(chosen_offer(&dec), Some(1), "{dec:?}");
}
