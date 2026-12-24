// SPDX-License-Identifier: GPL-3.0-or-later

//! Route-v46: a side talk that can end in a fight waits while the speaker
//! would outlast the party, on synthetic observations.

use std::collections::BTreeMap;

use cotoroid_content::plot::{EdgeKind, NodeKind, PlotGraph};
use cotoroid_core::World;
use cotoroid_playtest::{
    Decision, Observation, Policy, RoutePolicy, runner::synthetic_module_view,
};
use cotoroid_protocol::{
    Affordance, CharacterStatusView, CoreCommand, CoreEvent, DefaultAction, EntityDescriptor,
    EntityId, EntityKind, EntityView, Facing, ModuleView, Position, Query, QueryResult, Tick,
    WorldSnapshot,
};

const PLAYER: EntityId = EntityId::new(1, 0);
const SPEAKER: EntityId = EntityId::new(7, 0);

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
/// creature whose conversation ends with a script that turns it hostile.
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
            .push(descriptor(SPEAKER, "syn_speaker", Some(0)));
        let mut snapshot = World::synthetic(0).snapshot();
        snapshot.control.leader = Some(PLAYER);
        snapshot.control.party = vec![PLAYER];
        snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
        snapshot.entities = vec![
            entity_view(PLAYER, EntityKind::Creature),
            entity_view(SPEAKER, EntityKind::Creature),
        ];
        let mut graph = PlotGraph::new("test");
        let m_a = graph.node(NodeKind::Module, "module:m_a");
        let speaker = graph.node(NodeKind::Object, "obj:m_a/creature#0");
        graph.edge(m_a, EdgeKind::Contains, speaker, "");
        let start = graph.node(NodeKind::DialogueNode, "dlg:syn_threat");
        let turn = graph.node(NodeKind::Script, "script:syn_turn_hostile");
        graph.set_attr(turn, "changes_faction", "true");
        graph.edge(speaker, EdgeKind::StartsDialogue, start, "");
        graph.edge(start, EdgeKind::RunsScript, turn, "end");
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

fn talk(target: EntityId) -> Affordance {
    Affordance {
        target,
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
    }
}

fn status(actor: EntityId, max_hp: i32) -> QueryResult {
    QueryResult::CharacterStatus(Some(CharacterStatusView {
        actor,
        alive: true,
        current_hp: max_hp,
        max_hp,
        pending_level: None,
        skills: BTreeMap::new(),
        current_action: None,
    }))
}

/// The leader (40 hit points) with the speaker in view; `speaker_hp` is the
/// answer to the speaker's status query when it was asked.
fn results(speaker_hp: Option<i32>) -> Vec<QueryResult> {
    let mut out = vec![
        status(PLAYER, 40),
        QueryResult::Affordances(vec![talk(SPEAKER)]),
        QueryResult::Inventory(Vec::new()),
        QueryResult::Journal(Vec::new()),
    ];
    if let Some(hp) = speaker_hp {
        out.push(status(SPEAKER, hp));
    }
    out
}

fn talks(dec: &Decision) -> bool {
    dec.reasons.iter().any(|r| r.code == "talk_npc")
}

fn asks_speaker(dec: &Decision) -> bool {
    dec.queries
        .iter()
        .any(|q| matches!(q, Query::CharacterStatus { actor } if *actor == SPEAKER))
}

#[test]
fn a_talk_that_can_end_in_a_fight_waits_for_the_speakers_hit_points() {
    let mut rig = Rig::new();
    let first = rig.step(10, &[], &results(None));
    assert!(!talks(&first), "{:?}", first.reasons);
    let round0 = rig.step(11, &[], &[]);
    assert!(asks_speaker(&round0), "{:?}", round0.queries);
}

#[test]
fn a_speaker_that_would_outlast_the_party_is_not_talked_to() {
    let mut rig = Rig::new();
    let _ = rig.step(10, &[], &results(None));
    let dec = rig.step(11, &[], &results(Some(90)));
    assert!(!talks(&dec), "{:?}", dec.reasons);
}

#[test]
fn a_weak_speaker_is_talked_to_even_if_the_talk_ends_in_a_fight() {
    let mut rig = Rig::new();
    let _ = rig.step(10, &[], &results(None));
    let dec = rig.step(11, &[], &results(Some(15)));
    assert!(talks(&dec), "{:?}", dec.reasons);
}

#[test]
fn a_speaker_whose_talk_cannot_end_in_a_fight_is_talked_to_at_once() {
    let mut rig = Rig::new();
    rig.graph = PlotGraph::new("test");
    let dec = rig.step(10, &[], &results(None));
    assert!(talks(&dec), "{:?}", dec.reasons);
}

const CHEST: EntityId = EntityId::new(9, 0);

/// The speaker of `speaker_hp` hit points, already read, and a chest out of
/// sight beside it: what the sweep does with the chest.
fn sweep_by_speaker(speaker_hp: i32) -> Decision {
    let mut rig = Rig::new();
    rig.snapshot
        .entities
        .push(entity_view(CHEST, EntityKind::Placeable));
    let chest = Affordance {
        target: CHEST,
        kind: EntityKind::Placeable,
        action: Some(DefaultAction::OpenContainer),
        distance_mm: 20_000,
        in_range: false,
        line_of_sight: Some(false),
        hostile: None,
        open: Some(false),
        locked: Some(false),
        unavailable: None,
        extra: Vec::new(),
    };
    let with_chest = |hp: Option<i32>| {
        let mut r = results(hp);
        r[1] = QueryResult::Affordances(vec![talk(SPEAKER), chest.clone()]);
        r
    };
    let _ = rig.step(10, &[], &with_chest(None));
    rig.step(11, &[], &with_chest(Some(speaker_hp)))
}

fn opens_chest(dec: &Decision) -> bool {
    dec.commands
        .iter()
        .any(|c| matches!(c, CoreCommand::Interact { target, .. } if *target == CHEST))
}

#[test]
fn the_sweep_leaves_a_chest_beside_a_speaker_that_would_outlast_the_party() {
    let dec = sweep_by_speaker(90);
    assert!(!opens_chest(&dec), "{:?}", dec.reasons);
}

#[test]
fn the_sweep_opens_a_chest_beside_a_weak_speaker() {
    let dec = sweep_by_speaker(15);
    assert!(opens_chest(&dec), "{:?}", dec.reasons);
}
