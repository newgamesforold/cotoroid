// SPDX-License-Identifier: GPL-3.0-or-later

//! route-v45: the bot installs upgrades while the upgrade screen is open and
//! goes to a workbench read from content. Synthetic observations only.

use cotoroid_content::plot::{EdgeKind, NodeKind, PlotGraph, UpgradePart};
use cotoroid_core::World;
use cotoroid_playtest::{
    Decision, Observation, Policy, RoutePolicy, runner::synthetic_module_view,
};
use cotoroid_protocol::{
    CoreCommand, CraftBreakdownView, CraftPiece, CraftRecipeView, CraftScreenView, CraftStation,
    EntityDescriptor, EntityId, EntityKind, EntityView, EquipmentSlotOption, EquippedView, Facing,
    InstalledUpgradeView, ItemId, ItemOptionsView, ItemText, ItemUseCategory, ItemView,
    LegalTargetKinds, ModuleView, PlayContext, Position, Query, QueryResult, Tick,
    UpgradeCandidateView, UpgradeGateView, UpgradeHostView, UpgradeItemView, UpgradeScreenView,
    UpgradeSlotKind, UpgradeSlotView, WorldSnapshot,
};

struct Rig {
    player: EntityId,
    policy: RoutePolicy,
    graph: PlotGraph,
    module: ModuleView,
    snapshot: WorldSnapshot,
}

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

fn descriptor(id: EntityId, kind: EntityKind, tag: &str) -> EntityDescriptor {
    EntityDescriptor {
        id,
        kind,
        tag: Some(tag.to_string()),
        template: Some(tag.to_string()),
        model: None,
        head: None,
        git_index: Some(0),
        sound_audio: None,
    }
}

impl Rig {
    fn new() -> Self {
        let player = EntityId::new(1, 0);
        let mut module: ModuleView = synthetic_module_view("end_m01aa");
        module.player = player;
        module
            .entities
            .push(descriptor(player, EntityKind::Creature, "player"));
        let mut snapshot = World::synthetic(0).snapshot();
        snapshot.control.leader = Some(player);
        snapshot.control.party = vec![player];
        snapshot.entities = vec![entity_view(player, EntityKind::Creature)];
        snapshot.party_tactics = cotoroid_protocol::PartyTactics::Smart;
        Self {
            player,
            policy: RoutePolicy::new("end_m01ab"),
            graph: PlotGraph::new("test"),
            module,
            snapshot,
        }
    }

    fn step(&mut self, tick: u64, results: &[QueryResult]) -> Decision {
        self.snapshot.tick = Tick(tick);
        let obs = Observation {
            snapshot: &self.snapshot,
            events: &[],
            module: &self.module,
            query_results: results,
            graph: &self.graph,
        };
        self.policy.decide(&obs)
    }

    fn open_screen() -> Self {
        let mut rig = Self::new();
        rig.snapshot.control.context = PlayContext::UpgradeScreen;
        rig
    }
}

fn item(id: u32, slots: &[u8]) -> ItemView {
    ItemView {
        item: ItemId(id),
        base_item: 7,
        stack: 1,
        tag: format!("item{id}"),
        equip_slots: slots.iter().fold(0, |m, s| m | (1 << s)),
        usable: false,
        text: ItemText::default(),
    }
}

fn host(id: u32, slots: &[u8], worn: Option<EntityId>, filled: u8, count: u8) -> UpgradeHostView {
    UpgradeHostView {
        item: item(id, slots),
        equipped_by: worn,
        slot_count: count,
        filled,
    }
}

fn fit(id: u32, activates: bool) -> UpgradeCandidateView {
    UpgradeCandidateView {
        item: item(id, &[]),
        row: 1,
        activates,
    }
}

fn slot(
    n: u8,
    kind: UpgradeSlotKind,
    filled: bool,
    fits: Vec<UpgradeCandidateView>,
) -> UpgradeSlotView {
    UpgradeSlotView {
        slot: n,
        upgrade_type: 0,
        installed: filled.then(|| InstalledUpgradeView {
            row: 9,
            base_item: 1,
            tag: "x".to_string(),
            text: ItemText::default(),
        }),
        fits,
        kind,
    }
}

fn item_view(host: &UpgradeHostView, slots: Vec<UpgradeSlotView>) -> QueryResult {
    QueryResult::UpgradeItem(Some(UpgradeItemView {
        item: host.item.clone(),
        equipped_by: host.equipped_by,
        slots,
        gates: Vec::new(),
    }))
}

fn screen(hosts: Vec<UpgradeHostView>) -> QueryResult {
    QueryResult::UpgradeScreen(Some(UpgradeScreenView {
        selected: None,
        hosts,
        station: cotoroid_protocol::CraftStation::Workbench,
        creation_disabled: false,
        upgrade_disabled: false,
    }))
}

fn asked_items(dec: &Decision) -> Vec<ItemId> {
    dec.queries
        .iter()
        .map(|q| match q {
            Query::UpgradeItem { item } => *item,
            other => panic!("unexpected query {other:?}"),
        })
        .collect()
}

#[test]
fn an_open_screen_is_read_then_the_worn_weapon_is_asked_first() {
    let mut rig = Rig::open_screen();
    let dec = rig.step(10, &[]);
    assert!(matches!(dec.queries[..], [Query::UpgradeScreen]), "{dec:?}");

    let me = rig.player;
    let pack_weapon = host(50, &[4], None, 0, 1);
    let armour = host(30, &[1], Some(me), 0, 1);
    let weapon = host(20, &[4, 5], Some(me), 0, 1);
    let full = host(40, &[4], Some(me), 1, 1);
    let dec = rig.step(10, &[screen(vec![pack_weapon, armour, full, weapon])]);
    // Worn main hand, worn body, then the pack weapon; the full one is skipped.
    assert_eq!(asked_items(&dec), [ItemId(20), ItemId(30), ItemId(50)]);
}

#[test]
fn a_fitting_upgrade_is_installed_and_a_refusal_does_not_loop() {
    let mut rig = Rig::open_screen();
    let me = rig.player;
    let weapon = host(20, &[4], Some(me), 0, 2);
    let view = |fits: Vec<UpgradeCandidateView>| {
        item_view(
            &weapon,
            vec![
                slot(0, UpgradeSlotKind::Colour, true, vec![fit(77, false)]),
                slot(1, UpgradeSlotKind::Upgrade, false, fits),
            ],
        )
    };
    // Prefers the one that turns a property on, never touches the colour slot.
    let q = [view(vec![fit(60, false), fit(61, true)])];
    let dec = rig.step(10, &q);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::InstallUpgrade {
            actor: me,
            host: ItemId(20),
            slot: 1,
            upgrade: ItemId(61),
        }]
    );
    // The core refused it (or it came back): the same install is not repeated,
    // the next fit is tried, then the screen is closed.
    let dec = rig.step(11, &q);
    assert!(
        matches!(dec.commands[..], [CoreCommand::InstallUpgrade { upgrade, .. }] if upgrade == ItemId(60)),
        "{dec:?}"
    );
    let dec = rig.step(12, &q);
    // (route-v122) Nothing to make there either.
    assert!(dec.queries.is_empty() && dec.commands.is_empty(), "{dec:?}");
    let dec = rig.step(13, &[]);
    assert!(matches!(dec.queries[..], [Query::CraftScreen]), "{dec:?}");
    let dec = rig.step(13, &[QueryResult::CraftScreen(None)]);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: me }]
    );
}

/// A part of the graph's table: `tag` fits type 0 and is worth `cost`.
fn part(tag: &str, cost: u32) -> UpgradePart {
    UpgradePart {
        tag: tag.to_string(),
        template: tag.to_string(),
        upgrade_type: 0,
        cost,
    }
}

/// (route-v164) Of two fits the one worth more goes in, and the leader's weapon
/// is asked about before a companion's.
#[test]
fn the_dearest_fit_goes_in_and_the_leader_comes_first() {
    let mut rig = Rig::open_screen();
    let me = rig.player;
    rig.graph.upgrade_parts.insert(3, part("item60", 100));
    rig.graph.upgrade_parts.insert(4, part("item61", 900));
    let theirs = host(10, &[4], Some(EntityId::new(2, 0)), 0, 1);
    let mine = host(20, &[4], Some(me), 0, 1);
    let dec = rig.step(10, &[screen(vec![theirs, mine.clone()])]);
    assert!(
        matches!(
            dec.queries[..],
            [
                Query::UpgradeItem { item: ItemId(20) },
                Query::UpgradeItem { item: ItemId(10) },
                Query::Inventory { .. }
            ]
        ),
        "{dec:?}"
    );
    let row = |id, row| UpgradeCandidateView {
        row,
        ..fit(id, false)
    };
    let fits = vec![row(60, 3), row(61, 4)];
    let slots = vec![slot(0, UpgradeSlotKind::Upgrade, false, fits)];
    let dec = rig.step(11, &[item_view(&mine, slots)]);
    assert!(
        matches!(dec.commands[..], [CoreCommand::InstallUpgrade { upgrade, .. }] if upgrade == ItemId(61)),
        "{dec:?}"
    );
}

/// (route-v164) A fitted part comes out of worn gear once, when the pack holds
/// a dearer one; not for a cheaper one, nor out of an unworn weapon, nor when
/// a property of the weapon waits for the fitted one.
#[test]
fn a_fitted_part_makes_room_for_a_better_one() {
    let removed = |pack_cost: u32, worn: bool, gated: bool| {
        let mut rig = Rig::open_screen();
        let me = rig.player;
        rig.graph.upgrade_parts.insert(9, part("x", 300));
        rig.graph.upgrade_parts.insert(4, part("item61", pack_cost));
        let weapon = host(20, &[4], worn.then_some(me), 1, 1);
        let slots = vec![slot(0, UpgradeSlotKind::Upgrade, true, Vec::new())];
        let QueryResult::UpgradeItem(Some(mut view)) = item_view(&weapon, slots) else {
            unreachable!()
        };
        if gated {
            view.gates.push(UpgradeGateView {
                row: 9,
                active: true,
                property: 0,
                subtype: 0,
                cost_table: -1,
                cost_value: -1,
                text: None,
            });
        }
        let q = [
            QueryResult::UpgradeItem(Some(view)),
            QueryResult::Inventory(vec![item(61, &[])]),
        ];
        let takes = |dec: &Decision| {
            matches!(
                dec.commands[..],
                [CoreCommand::RemoveUpgrade { slot: 0, .. }]
            )
        };
        let first = takes(&rig.step(10, &q));
        assert!(!takes(&rig.step(11, &q)), "only once");
        first
    };
    assert!(removed(900, true, false));
    assert!(!removed(200, true, false), "a cheaper one");
    assert!(!removed(900, false, false), "not worn");
    assert!(!removed(900, true, true), "the weapon wants the fitted one");
}

/// (route-v169) With every worn slot filled a part is made for the leader's
/// weakest one, if it is worth twice what is in; none for a strong one.
#[test]
fn a_better_part_is_made_for_a_weak_one() {
    let made = |fitted: u32| {
        let mut rig = Rig::open_screen();
        let me = rig.player;
        rig.graph.upgrade_parts.insert(9, part("x", fitted));
        rig.graph.upgrade_parts.insert(1, part("syn_1", 500));
        rig.graph.upgrade_parts.insert(2, part("syn_2", 900));
        let weapon = host(20, &[4], Some(me), 1, 1);
        let full = vec![slot(0, UpgradeSlotKind::Upgrade, true, Vec::new())];
        rig.step(10, &[item_view(&weapon, full)]);
        rig.step(11, &[]);
        let list = vec![recipe(1, Some(0), 10, true), recipe(2, Some(0), 20, true)];
        let dec = rig.step(11, &[recipes(50, list)]);
        dec.commands.iter().find_map(|c| match c {
            CoreCommand::CraftItem { recipe, .. } => Some(*recipe),
            _ => None,
        })
    };
    assert_eq!(made(300), Some(2));
    assert_eq!(made(450), None, "900 is not more than twice 450");
}

/// (route-v166) Gear nobody wears gives its part to worn gear with room for one
/// of its type; not while a loose part is as good, nor when the worn one is.
#[test]
fn unworn_gear_gives_its_parts_to_worn_gear() {
    let taken = |worn_cost: Option<u32>, loose: bool| {
        let mut rig = Rig::open_screen();
        let me = rig.player;
        // Row 9 is what `slot` fits; the worn weapon may hold row 8.
        rig.graph.upgrade_parts.insert(9, part("x", 300));
        rig.graph.upgrade_parts.insert(4, part("item61", 300));
        rig.graph
            .upgrade_parts
            .insert(8, part("y", worn_cost.unwrap_or(0)));
        let mut held = slot(0, UpgradeSlotKind::Upgrade, worn_cost.is_some(), Vec::new());
        if let Some(i) = held.installed.as_mut() {
            i.row = 8;
        }
        let old = host(30, &[4], None, 1, 1);
        let q = [
            item_view(&host(20, &[4], Some(me), 0, 1), vec![held]),
            item_view(
                &old,
                vec![slot(0, UpgradeSlotKind::Upgrade, true, Vec::new())],
            ),
            QueryResult::Inventory(if loose {
                vec![item(61, &[])]
            } else {
                Vec::new()
            }),
        ];
        let dec = rig.step(10, &q);
        matches!(dec.commands[..], [CoreCommand::RemoveUpgrade { host, .. }] if host == ItemId(30))
    };
    assert!(taken(None, false), "an empty slot");
    assert!(taken(Some(100), false), "a cheaper part");
    assert!(!taken(Some(900), false), "a better part is in");
    assert!(!taken(None, true), "a loose part is as good");
}

/// (route-v170) The personal crystal comes out of spare gear and a companion's,
/// and one crystal that turns a property on makes room for it in the main
/// character's weapon; a common part moves no such crystal.
#[test]
fn the_personal_crystal_goes_to_the_main_character() {
    use cotoroid_content::plot::PLOT_PART_COST;
    let removed = |cost: u32, holder: Option<EntityId>, loose: bool| {
        let mut rig = Rig::open_screen();
        let me = rig.player;
        rig.graph.upgrade_parts.insert(9, part("item61", cost));
        rig.graph.upgrade_parts.insert(8, part("y", 100));
        let mut held = slot(0, UpgradeSlotKind::Upgrade, true, Vec::new());
        held.installed.as_mut().expect("filled").row = 8;
        let mut mine = item_view(&host(20, &[4], Some(me), 1, 1), vec![held]);
        if let QueryResult::UpgradeItem(Some(v)) = &mut mine {
            v.gates = vec![UpgradeGateView {
                row: 8,
                active: true,
                property: 0,
                subtype: 0,
                cost_table: -1,
                cost_value: -1,
                text: None,
            }];
        }
        let full = vec![slot(0, UpgradeSlotKind::Upgrade, !loose, Vec::new())];
        let other = item_view(&host(30, &[4], holder, 1, 1), full);
        let pack = if loose {
            vec![item(61, &[])]
        } else {
            Vec::new()
        };
        let dec = rig.step(10, &[mine, other, QueryResult::Inventory(pack)]);
        match dec.commands[..] {
            [CoreCommand::RemoveUpgrade { host, .. }] => Some(host.0),
            _ => None,
        }
    };
    let friend = Some(EntityId {
        index: 77,
        generation: 0,
    });
    assert_eq!(removed(PLOT_PART_COST, None, false), Some(30), "spare");
    assert_eq!(removed(PLOT_PART_COST, friend, false), Some(30), "worn");
    assert_eq!(removed(PLOT_PART_COST, None, true), Some(20), "makes room");
    assert_eq!(removed(900, None, false), None, "a common part");
    assert_eq!(removed(900, None, true), None, "a loose common part");
}

/// (route-v166) With money enough a weapon nobody wants is broken down before
/// anything is made, once its worth to the party is read; never an upgrade
/// part, nor a weapon that is better, nor by a party short of credits.
#[test]
fn spare_gear_is_broken_down_for_pieces() {
    let broken = |credits: u32, comparison: i32, tag: &str| {
        let mut rig = Rig::open_screen();
        let me = rig.player;
        rig.graph.crafts = true;
        rig.graph.upgrade_parts.insert(9, part("a_part", 300));
        let weapon = host(20, &[4], Some(me), 0, 1);
        let empty = vec![slot(0, UpgradeSlotKind::Upgrade, false, Vec::new())];
        rig.step(10, &[item_view(&weapon, empty)]);
        let QueryResult::CraftScreen(Some(mut view)) = recipes(0, Vec::new()) else {
            unreachable!()
        };
        view.breakdown = vec![CraftBreakdownView {
            item: ItemView {
                tag: tag.to_string(),
                ..item(70, &[4])
            },
            gives: 12,
            needs_confirm: false,
        }];
        let q = [
            QueryResult::CraftScreen(Some(view)),
            QueryResult::Credits(credits),
        ];
        rig.step(11, &[]);
        let dec = rig.step(11, &q);
        if dec.reasons[0].code != "spare_gear_unread" {
            return false;
        }
        let dec = rig.step(12, &[]);
        assert!(
            matches!(
                dec.queries[..],
                [Query::ItemOptions {
                    item: ItemId(70),
                    ..
                }]
            ),
            "{dec:?}"
        );
        rig.step(
            12,
            &[QueryResult::ItemOptions(Some(ItemOptionsView {
                equipment: vec![EquipmentSlotOption {
                    slot: 4,
                    legal: true,
                    comparison: Some(comparison),
                }],
                item: ItemId(70),
                activation_power: None,
                raw_talent_category: None,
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
            }))],
        );
        rig.step(13, &[]);
        let dec = rig.step(13, &q);
        dec.commands
            == vec![CoreCommand::BreakDownItem {
                actor: me,
                item: ItemId(70),
            }]
    };
    assert!(broken(50_000, -400, "old_sword"));
    assert!(!broken(500, -400, "old_sword"), "the credits are needed");
    assert!(!broken(50_000, 40, "old_sword"), "it is better");
    assert!(!broken(50_000, -400, "a_part"), "an upgrade part");
}

#[test]
fn a_screen_with_nothing_to_fill_is_closed() {
    let mut rig = Rig::open_screen();
    let me = rig.player;
    let dec = rig.step(10, &[QueryResult::UpgradeScreen(None)]);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: me }]
    );
    let full = host(40, &[4], Some(me), 1, 1);
    let dec = rig.step(11, &[screen(vec![full])]);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: me }]
    );
    // Slots without a fit, or filled ones, give nothing to install.
    let weapon = host(20, &[4], Some(me), 0, 1);
    let dec = rig.step(
        12,
        &[item_view(
            &weapon,
            vec![slot(0, UpgradeSlotKind::Upgrade, false, Vec::new())],
        )],
    );
    // (route-v122) Nothing to make there either.
    assert!(dec.queries.is_empty() && dec.commands.is_empty(), "{dec:?}");
    let dec = rig.step(13, &[]);
    assert!(matches!(dec.queries[..], [Query::CraftScreen]), "{dec:?}");
    let dec = rig.step(13, &[QueryResult::CraftScreen(None)]);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: me }]
    );
}

fn recipe(id: u16, upgrade_type: Option<u8>, cost: u32, can: bool) -> CraftRecipeView {
    CraftRecipeView {
        recipe: id,
        template: format!("syn_{id}"),
        base_item: 11,
        text: ItemText::default(),
        group: 0,
        skill: 5,
        rank: 10,
        cost,
        skill_met: can,
        affordable: true,
        template_known: true,
        needs_confirm: false,
        upgrade_type,
    }
}

fn recipes(pieces: u32, recipes: Vec<CraftRecipeView>) -> QueryResult {
    QueryResult::CraftScreen(Some(CraftScreenView {
        station: CraftStation::Workbench,
        piece: CraftPiece::Components,
        pieces,
        confirm_cost_above: 1000,
        confirm_yield_above: 250,
        crafter: None,
        creation_disabled: false,
        recipes,
        breakdown: Vec::new(),
    }))
}

/// (route-v122) An upgrade is made for an empty slot of worn gear: the dearest
/// the slot's share of the components pays for, never one of another type or
/// beyond the party's skill, and no recipe twice.
#[test]
fn an_upgrade_is_made_for_an_empty_worn_slot() {
    let mut rig = Rig::open_screen();
    let me = rig.player;
    let other = EntityId::new(2, 0);
    let typed = |t: u8| {
        let mut s = slot(t, UpgradeSlotKind::Upgrade, false, Vec::new());
        s.upgrade_type = t;
        s
    };
    let items = [
        item_view(&host(30, &[4], Some(other), 0, 1), vec![typed(5)]),
        item_view(&host(20, &[4], Some(me), 0, 2), vec![typed(1), typed(2)]),
        item_view(&host(50, &[4], None, 0, 1), vec![typed(7)]),
    ];
    let all = || {
        vec![
            recipe(1, None, 1, true),
            recipe(2, Some(1), 10, true),
            recipe(3, Some(1), 30, true),
            recipe(4, Some(1), 90, true),
            recipe(5, Some(1), 31, false),
            recipe(6, Some(2), 40, true),
            recipe(7, Some(5), 5, true),
            recipe(8, Some(7), 5, true),
        ]
    };
    let mut made = Vec::new();
    for t in 0..10 {
        let dec = rig.step(10 + 2 * t, &items);
        assert!(dec.queries.is_empty() && dec.commands.is_empty(), "{dec:?}");
        let dec = rig.step(11 + 2 * t, &[]);
        assert!(matches!(dec.queries[..], [Query::CraftScreen]), "{dec:?}");
        // Three slots can be filled: 30 of 100 is the first one's share.
        let dec = rig.step(11 + 2 * t, &[recipes(100, all())]);
        match dec.commands[..] {
            [CoreCommand::CraftItem { actor, recipe }] if actor == me => made.push(recipe),
            [CoreCommand::CloseUpgradeScreen { .. }] => break,
            _ => panic!("{dec:?}"),
        }
    }
    // The slots stay empty here, so every recipe of a worn slot is used once.
    assert_eq!(made, [3, 2, 4, 6, 7]);
}

const BENCH: EntityId = EntityId::new(10, 0);

/// A module with a workbench placeable whose script opens the upgrade screen.
fn bench_rig() -> Rig {
    let mut rig = Rig::new();
    rig.module.module = "hall".to_string();
    let g = &mut rig.graph;
    let hall = g.node(NodeKind::Module, "module:hall");
    let bench = g.node(NodeKind::Object, "obj:hall/placeable#0");
    let script = g.node(NodeKind::Script, "script:use_bench");
    g.set_attr(script, "opens_upgrade_screen", "true");
    g.edge(hall, EdgeKind::Contains, bench, "");
    g.edge(bench, EdgeKind::RunsScript, script, "OnUsed");
    rig.module
        .entities
        .push(descriptor(BENCH, EntityKind::Placeable, "bench"));
    rig.snapshot
        .entities
        .push(entity_view(BENCH, EntityKind::Placeable));
    rig
}

fn round_zero(rig: &Rig, worn: &[ItemView], pack: Vec<ItemView>) -> Vec<QueryResult> {
    let mut v = vec![
        QueryResult::Affordances(Vec::new()),
        QueryResult::Inventory(pack),
        QueryResult::Equipment(
            worn.iter()
                .map(|i| EquippedView {
                    slot: 4,
                    item: i.clone(),
                })
                .collect(),
        ),
        QueryResult::Journal(Vec::new()),
    ];
    let _ = rig;
    v.insert(0, QueryResult::Credits(0));
    v
}

#[test]
fn a_workbench_is_visited_when_a_pack_upgrade_fits_worn_gear_and_not_again() {
    let mut rig = bench_rig();
    let me = rig.player;
    let sword = item(20, &[4]);
    let q = round_zero(&rig, std::slice::from_ref(&sword), vec![item(60, &[])]);
    // The pack and the worn gear are read; the worn weapon is asked about.
    let dec = rig.step(10, &q);
    assert_eq!(asked_items(&dec), [ItemId(20)], "{dec:?}");
    // A fitting upgrade: the next tick walks to the bench.
    let host = host(20, &[4], Some(me), 0, 1);
    let probe = [item_view(
        &host,
        vec![slot(
            0,
            UpgradeSlotKind::Upgrade,
            false,
            vec![fit(60, false)],
        )],
    )];
    let dec = rig.step(10, &probe);
    assert_eq!(dec.reasons[0].code, "upgrade_probe_read", "{dec:?}");
    let dec = rig.step(11, &q);
    assert_eq!(dec.reasons[0].code, "visit_workbench", "{dec:?}");
    assert!(
        matches!(dec.commands[..], [CoreCommand::Interact { target, .. }] if target == BENCH),
        "{dec:?}"
    );
    // The screen opens and closes; the same pack does not send the bot back.
    rig.snapshot.control.context = PlayContext::UpgradeScreen;
    let _ = rig.step(20, &[]);
    rig.snapshot.control.context = PlayContext::World;
    let dec = rig.step(30, &q);
    assert!(
        dec.reasons.iter().all(|r| r.code != "visit_workbench"),
        "{dec:?}"
    );
}

/// (route-v175) A step that runs past foes it spares stops at no workbench
/// (the HK-50s of Nar Shaddaa shot the party at one).
#[test]
fn a_run_past_spared_foes_stops_at_no_workbench() {
    let visits = |words: &str| {
        let mut rig = bench_rig();
        let plan = cotoroid_playtest::goals::GoalPlan::parse(&format!(
            "planet p\nmain away module:end{words}\nmain last gameend\n"
        ))
        .expect("a plan");
        rig.policy = RoutePolicy::new("end").with_goals(plan);
        let me = rig.player;
        let sword = item(20, &[4]);
        let q = round_zero(&rig, std::slice::from_ref(&sword), vec![item(60, &[])]);
        let host = host(20, &[4], Some(me), 0, 1);
        let fits = vec![slot(
            0,
            UpgradeSlotKind::Upgrade,
            false,
            vec![fit(60, false)],
        )];
        let _ = rig.step(10, &q);
        let _ = rig.step(10, &[item_view(&host, fits)]);
        (11..20).any(|t| {
            let dec = rig.step(t, &q);
            dec.reasons.iter().any(|r| r.code == "visit_workbench")
        })
    };
    assert!(visits(""));
    assert!(!visits(" @spare:hk501"));
}

/// (route-v126) A ship with a galaxy map and a workbench: the pack's upgrades
/// are fitted before the map is used.
#[test]
fn the_ships_workbench_comes_before_its_map() {
    const MAP: EntityId = EntityId::new(11, 0);
    let mut rig = bench_rig();
    let g = &mut rig.graph;
    let hall = g.node(NodeKind::Module, "module:hall");
    let map = g.node(NodeKind::Object, "obj:hall/placeable#1");
    let script = g.node(NodeKind::Script, "script:open_map");
    g.set_attr(script, "opens_galaxy_map", "true");
    g.edge(hall, EdgeKind::Contains, map, "");
    g.edge(map, EdgeKind::RunsScript, script, "OnUsed");
    rig.module
        .entities
        .push(descriptor(MAP, EntityKind::Placeable, "map"));
    rig.module.entities.last_mut().expect("the map").git_index = Some(1);
    rig.snapshot
        .entities
        .push(entity_view(MAP, EntityKind::Placeable));
    let me = rig.player;
    let sword = item(20, &[4]);
    let q = round_zero(&rig, std::slice::from_ref(&sword), vec![item(60, &[])]);
    let dec = rig.step(10, &q);
    assert_eq!(asked_items(&dec), [ItemId(20)], "{dec:?}");
    let host = host(20, &[4], Some(me), 0, 1);
    let fits = vec![slot(
        0,
        UpgradeSlotKind::Upgrade,
        false,
        vec![fit(60, false)],
    )];
    let _ = rig.step(10, &[item_view(&host, fits)]);
    let dec = rig.step(11, &q);
    assert_eq!(dec.reasons[0].code, "visit_workbench", "{dec:?}");
    // The upgrades are in: now the map.
    rig.snapshot.control.context = PlayContext::UpgradeScreen;
    let _ = rig.step(20, &[]);
    rig.snapshot.control.context = PlayContext::World;
    let dec = rig.step(30, &q);
    assert_eq!(dec.reasons[0].code, "use_console", "{dec:?}");
}

#[test]
fn no_workbench_trip_when_nothing_fits() {
    let mut rig = bench_rig();
    let me = rig.player;
    let sword = item(20, &[4]);
    let q = round_zero(&rig, std::slice::from_ref(&sword), vec![item(60, &[])]);
    let _ = rig.step(10, &q);
    let host = host(20, &[4], Some(me), 0, 1);
    let probe = [item_view(
        &host,
        vec![slot(0, UpgradeSlotKind::Upgrade, false, Vec::new())],
    )];
    let _ = rig.step(10, &probe);
    let dec = rig.step(11, &q);
    assert!(
        dec.reasons.iter().all(|r| r.code != "visit_workbench"),
        "{dec:?}"
    );
}

#[test]
fn a_screen_with_upgrading_off_is_closed_without_an_install() {
    // (ADR-0065) Every install would be refused, and each refusal would mark
    // a good fit as tried for the next bench.
    let mut rig = Rig::open_screen();
    let me = rig.player;
    let weapon = host(20, &[4], Some(me), 0, 1);
    let QueryResult::UpgradeScreen(Some(mut view)) = screen(vec![weapon]) else {
        unreachable!()
    };
    view.upgrade_disabled = true;
    view.creation_disabled = true;
    let dec = rig.step(10, &[QueryResult::UpgradeScreen(Some(view))]);
    assert!(dec.queries.is_empty(), "{dec:?}");
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: me }]
    );
}

/// (route-v122) One half of a KotOR II workbench makes items and installs
/// none: what fits is left for the other half, and nothing is marked as tried.
#[test]
fn a_screen_that_only_makes_items_installs_nothing() {
    let mut rig = Rig::open_screen();
    let me = rig.player;
    let weapon = host(20, &[4], Some(me), 0, 1);
    let QueryResult::UpgradeScreen(Some(mut view)) = screen(vec![weapon.clone()]) else {
        unreachable!()
    };
    view.upgrade_disabled = true;
    let dec = rig.step(10, &[QueryResult::UpgradeScreen(Some(view.clone()))]);
    assert_eq!(asked_items(&dec), [ItemId(20)]);
    // One slot has its part waiting in the pack; the other is made for.
    let mut empty = slot(2, UpgradeSlotKind::Upgrade, false, Vec::new());
    empty.upgrade_type = 4;
    let waiting = slot(1, UpgradeSlotKind::Upgrade, false, vec![fit(60, false)]);
    let fitting = item_view(&weapon, vec![waiting, empty]);
    let dec = rig.step(10, std::slice::from_ref(&fitting));
    assert!(dec.commands.is_empty(), "{dec:?}");
    rig.step(11, &[]);
    let dec = rig.step(
        11,
        &[recipes(
            50,
            vec![recipe(1, Some(0), 10, true), recipe(2, Some(4), 10, true)],
        )],
    );
    assert!(
        matches!(dec.commands[..], [CoreCommand::CraftItem { recipe: 2, .. }]),
        "{dec:?}"
    );
    // The other half installs and does not ask for recipes.
    view.upgrade_disabled = false;
    view.creation_disabled = true;
    rig.step(20, &[QueryResult::UpgradeScreen(Some(view))]);
    let dec = rig.step(20, std::slice::from_ref(&fitting));
    assert!(
        matches!(dec.commands[..], [CoreCommand::InstallUpgrade { upgrade, .. }] if upgrade == ItemId(60)),
        "{dec:?}"
    );
    let dec = rig.step(21, &[fitting]);
    assert_eq!(
        dec.commands,
        vec![CoreCommand::CloseUpgradeScreen { actor: me }]
    );
}
