// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056 decision 11.8: with Smart party tactics a companion's hostile
//! area power (any hostile talent whose script harms the user's side) is never
//! used where its blast may catch a friend, the caster included: not at a melee
//! foe closing on the party (the blast lands where the foe is when the cast
//! takes effect), not at a creature the script picks after a talent search
//! answered for another, and not at a place beside a friend.
//!
//! ADR-0056 decision 12: under Smart a companion never throws a grenade (a
//! hostile power from a carried item, its own or the party's pack) by any
//! path; Classic companions still do.
//!
//! Room 0 of the synthetic area is replaced by an open 6 x 10 m floor. The
//! companion `SYN_M` joins the party at load; the hostiles `SYN_H` and
//! `SYN_G` are faction 1 of the synthetic `repute.2da`. The grenade's power
//! (row 0 of the synthetic `spells.2da`) damages everything in a sphere
//! around its target location; that is only in its synthetic impact script.
//! Synthetic content only.

use crate::combat_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::tactics::{TalentUse, hostile_talents, kept_for_player, talent_value};
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::WALKABLE_MATERIAL;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{ItemProp, World};
use cotoroid_formats::gff::Value;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, PartyTactics};
use cotoroid_save::native::NativeSave;

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use interact_common::move_object;
use perception_common::{add_creature, by_tag, obj, set_creature};
use scripts_common::{E, St, TestModule, act, call, d};

/// The grenade's power.
const BLAST: i32 = 0;
/// The talent category the companion's search asks for.
const POWER_CATEGORY: i32 = 0x1101;
/// The synthetic activation property (`ITEM_PROPERTY_ACTIVATE_ITEM`).
const ACTIVATE: i32 = 10;
/// A base item without equipment slots (a consumable).
const CONSUMABLE: i32 = 3;
/// The blast's radius (m).
const RADIUS: f32 = 2.0;

fn open_room(w: u32, h: u32) -> Vec<u8> {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for y in 0..=h {
        for x in 0..=w {
            #[allow(clippy::cast_precision_loss)]
            m.vertices.push([x as f32, y as f32, 0.0]);
        }
    }
    let at = |x: u32, y: u32| y * (w + 1) + x;
    for y in 0..h {
        for x in 0..w {
            m.push_face(
                [at(x, y), at(x + 1, y), at(x + 1, y + 1)],
                WALKABLE_MATERIAL,
            );
            m.push_face(
                [at(x, y), at(x + 1, y + 1), at(x, y + 1)],
                WALKABLE_MATERIAL,
            );
        }
    }
    m.perimeters.push(0);
    m.to_bytes().expect("wok")
}

fn spells_2da() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "category",
            "maxcr",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "conjanim",
            "hostilesetting",
            "exclusion",
        ],
        &[&[
            "Blast",
            "50",
            "0",
            "****",
            "1",
            "ip0",
            "0x1101",
            "3",
            "L",
            "syn_blast",
            "170",
            "1330",
            "0",
            "hand",
            "1",
            "0x00",
        ]],
    )
    .to_binary()
    .expect("2da")
}

/// A sphere search of [`RADIUS`] around the spell's target location.
fn shape(first: bool) -> E {
    call(
        if first {
            "GetFirstObjectInShape"
        } else {
            "GetNextObjectInShape"
        },
        vec![
            E::I(4),
            E::F(RADIUS),
            call("GetSpellTargetLocation", vec![]),
            E::I(0),
            E::I(1),
            E::V(0.0, 0.0, 0.0),
        ],
    )
}

fn damage_var(k: usize) -> St {
    d(
        "ApplyEffectToObject",
        vec![
            E::I(0),
            call("EffectDamage", vec![E::I(15)]),
            E::Var(k),
            E::F(0.0),
        ],
    )
}

/// What the companion does when it sees an enemy.
#[derive(Clone, Copy)]
enum Hook {
    /// `ActionAttack(enemy)`.
    Plain,
    /// Asks for its best talent and uses it on `SYN_G`.
    QueryAtG,
    /// Asks for its best talent and uses it at `SYN_G`'s location.
    QueryAtGPlace,
    /// Asks for its best talent and uses it at `SYN_H`'s location.
    QueryAtHPlace,
    /// Uses `TalentSpell(BLAST)` on `SYN_H` with no search.
    DirectAtH,
    /// Uses `TalentSpell(BLAST)` at `SYN_H`'s location with no search.
    DirectAtHPlace,
}

/// The module: the player at (0.5, 0.5), `SYN_M` at `m`, `SYN_H` at `h`,
/// `SYN_G` at `g` when given; 500 hit points each. `extra` is appended to
/// the module-load script.
fn module(
    hook: Hook,
    m_at: (f32, f32),
    h_at: (f32, f32),
    g_at: Option<(f32, f32)>,
    extra: Vec<St>,
) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("syn_r0.wok", open_room(6, 10));
    m.file("spells.2da", spells_2da());
    m.file("syn_mc.mdl", combat_model());
    move_object(&mut m, "Creature List", 0, 40.0, 40.0);
    move_object(&mut m, "Placeable List", 0, 40.0, 40.0);
    move_object(&mut m, "Placeable List", 1, 41.0, 40.0);
    move_object(&mut m, "TriggerList", 0, 40.0, 40.0);
    add_creature(&mut m, "syn_m", "SYN_M", (m_at.0, m_at.1, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (h_at.0, h_at.1, 0.0), 1, Some(3));
    let mut all = vec!["syn_m", "syn_h"];
    if let Some((x, y)) = g_at {
        add_creature(&mut m, "syn_g", "SYN_G", (x, y, 0.0), 1, Some(3));
        all.push("syn_g");
    }
    for t in all {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(500));
        }
    }
    m.script(
        "syn_blast",
        vec![
            St::Local(shape(true)),
            damage_var(0),
            St::Local(shape(false)),
            damage_var(1),
            St::Local(shape(false)),
            damage_var(2),
            St::Local(shape(false)),
            damage_var(3),
        ],
    );
    let perceived = || call("GetLastPerceived", vec![]);
    let enemy = |act: Vec<St>| {
        St::If(
            call("GetLastPerceptionSeen", vec![]),
            vec![St::If(
                call("GetIsEnemy", vec![perceived(), E::SelfObj]),
                act,
                vec![],
            )],
            vec![],
        )
    };
    let query = |use_it: St| {
        vec![
            St::Local(call(
                "GetCreatureTalentBest",
                vec![
                    E::I(POWER_CATEGORY),
                    E::I(20),
                    E::SelfObj,
                    E::I(0),
                    E::I(-1),
                    E::I(-1),
                ],
            )),
            enemy(vec![St::If(
                call("GetIsTalentValid", vec![E::Var(0)]),
                vec![use_it],
                vec![],
            )]),
        ]
    };
    let at_place = |tag: &str| {
        d(
            "ActionUseTalentAtLocation",
            vec![E::Var(0), call("GetLocation", vec![obj(tag)])],
        )
    };
    let body = match hook {
        Hook::Plain => vec![enemy(vec![d("ActionAttack", vec![perceived(), E::I(0)])])],
        Hook::QueryAtG => query(d("ActionUseTalentOnObject", vec![E::Var(0), obj("SYN_G")])),
        Hook::QueryAtGPlace => query(at_place("SYN_G")),
        Hook::QueryAtHPlace => query(at_place("SYN_H")),
        Hook::DirectAtH => vec![
            St::Local(call("TalentSpell", vec![E::I(BLAST)])),
            enemy(vec![d(
                "ActionUseTalentOnObject",
                vec![E::Var(0), obj("SYN_H")],
            )]),
        ],
        Hook::DirectAtHPlace => vec![
            St::Local(call("TalentSpell", vec![E::I(BLAST)])),
            enemy(vec![at_place("SYN_H")]),
        ],
    };
    m.script("syn_ff_notice", body);
    m.hook("syn_m.utc", "ScriptOnNotice", "syn_ff_notice");
    // Solo mode keeps the companion where it stands (no follow); it does
    // not touch the tactician's talent choices.
    let mut join = vec![
        d("AddPartyMember", vec![E::I(2), obj("SYN_M")]),
        d("SetSoloMode", vec![E::I(1)]),
    ];
    join.extend(extra);
    m.script("syn_ff_join", join);
    m.on_module_load("syn_ff_join");
    m
}

fn load(m: &TestModule) -> World {
    let mut world = m
        .load_seeded(
            ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
            0,
        )
        .world;
    perception_common::engage_hostiles(&mut world);
    world
}

fn set(world: &mut World, tactics: PartyTactics) {
    let (events, _) = world.step(&[cmd(900, CoreCommand::SetPartyTactics { tactics })]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
}

/// A grenade (one unit) whose power is [`BLAST`] in `owner`'s pack.
fn grenade(world: &mut World, owner: EntityId) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_NADE".into(),
            base_item: CONSUMABLE,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: false,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: BLAST,
                uses_per_day: None,
                upgrade: None,
                ..Default::default()
            }],
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(owner),
        })
        .expect("the companion holds items")
}

/// [`BLAST`] as a Force power `owner` knows (no item; it costs nothing).
fn power(world: &mut World, owner: EntityId) {
    assert!(world.learn_power(owner, BLAST));
}

fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// The casts `caster` started, as (power, object aimed at).
fn casts(events: &[CoreEvent], caster: EntityId) -> Vec<(i32, Option<EntityId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                caster: c,
                spell,
                target,
                ..
            } if *c == caster => Some((*spell, *target)),
            _ => None,
        })
        .collect()
}

fn hp(world: &World, id: EntityId) -> i32 {
    world.sheet(id).unwrap().hit_points
}

fn uses(world: &World, key: &str) -> u64 {
    world.ai_stats().talent_uses.get(key).copied().unwrap_or(0)
}

// ---- the attack hook: a melee foe closing on the party ----------------------------

#[test]
fn no_area_power_at_a_melee_foe_closing_on_the_party_adr0056() {
    // `SYN_H` stands 5 m from the companion: a 2 m blast round it reaches
    // nobody now. It attacks the companion from the start, so it will be
    // beside it when a grenade lands.
    let fight = |attacking: bool, tactics: PartyTactics| {
        let extra = if attacking {
            vec![d(
                "AssignCommand",
                vec![
                    obj("SYN_H"),
                    act(vec![d("ActionAttack", vec![obj("SYN_M"), E::I(0)])]),
                ],
            )]
        } else {
            vec![]
        };
        let m = module(Hook::Plain, (1.5, 1.5), (1.5, 6.5), None, extra);
        let mut world = load(&m);
        let (c, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
        power(&mut world, c);
        set(&mut world, tactics);
        let nade = TalentUse {
            spell: BLAST,
            item: None,
            special: false,
        };
        (world, c, h, nade)
    };
    // Standing still, the foe can be grenaded.
    let (world, c, h, nade) = fight(false, PartyTactics::Smart);
    assert!(talent_value(&world, c, nade, h).is_some(), "a clear blast");

    // Closing on the companion: refused, and never thrown in the fight.
    let (mut world, c, h, nade) = fight(true, PartyTactics::Smart);
    run(&mut world, 5);
    assert_eq!(world.attempted_attack_target(h), Some(c));
    assert_eq!(talent_value(&world, c, nade, h), None, "it closes on us");
    let before = hp(&world, c);
    let events = run(&mut world, 600);
    assert!(casts(&events, c).is_empty(), "{:?}", casts(&events, c));
    let own: i32 = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                target,
                source,
                amount,
                ..
            } if *target == c && *source == Some(c) => Some(*amount),
            _ => None,
        })
        .sum();
    assert_eq!(own, 0, "the companion never hit itself");
    assert!(hp(&world, c) <= before);
}

// ---- a talent search: the script aims elsewhere -----------------------------------

#[test]
fn a_searched_area_power_goes_where_it_was_weighed_adr0056() {
    // `SYN_H` (nearest the companion, clear of everyone) is what the search
    // weighs the grenade against; the script aims it at `SYN_G`, beside the
    // player.
    let m = module(
        Hook::QueryAtG,
        (4.5, 1.5),
        (4.5, 5.0),
        Some((0.5, 2.0)),
        vec![],
    );
    let mut world = load(&m);
    let (c, h, g) = (
        by_tag(&world, "SYN_M"),
        by_tag(&world, "SYN_H"),
        by_tag(&world, "SYN_G"),
    );
    let player = world.control().leader().unwrap();
    power(&mut world, c);
    set(&mut world, PartyTactics::Smart);
    let events = run(&mut world, 400);
    let thrown = casts(&events, c);
    assert!(
        thrown.iter().all(|t| t.1 != Some(g)),
        "never at the foe beside the player: {thrown:?}"
    );
    assert_eq!(
        thrown.first(),
        Some(&(BLAST, Some(h))),
        "where it was weighed"
    );
    assert_eq!(hp(&world, player), world.max_vitality(player).unwrap().0);

    // Classic: the script's own aim stands (as before).
    let mut world = load(&m);
    let c = by_tag(&world, "SYN_M");
    power(&mut world, c);
    set(&mut world, PartyTactics::Classic);
    let events = run(&mut world, 400);
    assert_eq!(casts(&events, c).first(), Some(&(BLAST, Some(g))));
}

// ---- a use at a location ------------------------------------------------------------

#[test]
fn no_area_power_at_a_place_beside_a_friend_adr0056() {
    // At `SYN_G`'s place, 1.5 m from the player: refused at the moment of
    // use.
    let m = module(
        Hook::QueryAtGPlace,
        (4.5, 1.5),
        (4.5, 5.0),
        Some((0.5, 2.0)),
        vec![],
    );
    let mut world = load(&m);
    let c = by_tag(&world, "SYN_M");
    let player = world.control().leader().unwrap();
    power(&mut world, c);
    set(&mut world, PartyTactics::Smart);
    let events = run(&mut world, 400);
    assert!(casts(&events, c).is_empty(), "{:?}", casts(&events, c));
    assert!(uses(&world, "spell:friendly_fire") >= 1);
    assert!(world.ai_stats().tactics_friendly_fire_refused >= 1);
    assert_eq!(hp(&world, player), world.max_vitality(player).unwrap().0);

    // At `SYN_H`'s place, clear of everyone: thrown.
    let m = module(
        Hook::QueryAtHPlace,
        (4.5, 1.5),
        (4.5, 5.0),
        Some((0.5, 2.0)),
        vec![],
    );
    let mut world = load(&m);
    let c = by_tag(&world, "SYN_M");
    power(&mut world, c);
    set(&mut world, PartyTactics::Smart);
    let events = run(&mut world, 400);
    assert_eq!(
        casts(&events, c).first(),
        Some(&(BLAST, None)),
        "at a place"
    );
    assert_eq!(uses(&world, "spell:friendly_fire"), 0);

    // Classic: the place beside the player is not refused (as before).
    let m = module(
        Hook::QueryAtGPlace,
        (4.5, 1.5),
        (4.5, 5.0),
        Some((0.5, 2.0)),
        vec![],
    );
    let mut world = load(&m);
    let c = by_tag(&world, "SYN_M");
    power(&mut world, c);
    set(&mut world, PartyTactics::Classic);
    let events = run(&mut world, 400);
    assert_eq!(casts(&events, c).first(), Some(&(BLAST, None)));
    assert_eq!(world.ai_stats().tactics_friendly_fire_refused, 0);
}

#[test]
fn no_area_power_at_the_casters_own_feet_adr0056() {
    // `SYN_H` beside the companion: its place is a blast round the thrower.
    let m = module(
        Hook::QueryAtHPlace,
        (4.5, 3.5),
        (4.5, 5.0),
        Some((0.5, 9.0)),
        vec![],
    );
    let mut world = load(&m);
    let c = by_tag(&world, "SYN_M");
    power(&mut world, c);
    set(&mut world, PartyTactics::Smart);
    let events = run(&mut world, 400);
    assert!(casts(&events, c).is_empty(), "{:?}", casts(&events, c));
    assert_eq!(hp(&world, c), 500);
}

// ---- decision 12: grenades are the player's ---------------------------------------

/// The module of `hook` with the companion at (4.5, 1.5), `SYN_H` at
/// (4.5, 6.5) and `SYN_G` at (5.5, 7.0): a 2 m blast at either hostile
/// reaches nobody on the party's side.
fn clear(hook: Hook) -> TestModule {
    module(hook, (4.5, 1.5), (4.5, 6.5), Some((5.5, 7.0)), vec![])
}

#[test]
fn a_smart_companion_never_throws_a_grenade_adr0056() {
    for hook in [
        Hook::Plain,
        Hook::QueryAtG,
        Hook::QueryAtHPlace,
        Hook::DirectAtH,
        Hook::DirectAtHPlace,
    ] {
        for party_pack in [false, true] {
            let m = clear(hook);
            let mut world = load(&m);
            let c = by_tag(&world, "SYN_M");
            let player = world.control().leader().unwrap();
            let item = grenade(&mut world, if party_pack { player } else { c });
            set(&mut world, PartyTactics::Smart);
            assert!(kept_for_player(&world, c, BLAST, Some(item)));
            assert!(
                !kept_for_player(&world, player, BLAST, Some(item)),
                "the player-controlled leader keeps its own choice"
            );
            assert!(hostile_talents(&world, c).is_empty());
            let events = run(&mut world, 400);
            let case = format!("{} pack={party_pack}", hook_name(hook));
            assert!(
                casts(&events, c).is_empty(),
                "{case}: {:?}",
                casts(&events, c)
            );
            assert!(world.item(item).is_some(), "{case}: the grenade is kept");
            let withheld = world.ai_stats().tactics_grenades_withheld;
            if matches!(hook, Hook::DirectAtH | Hook::DirectAtHPlace) {
                // The script's own talent reaches the last check.
                assert!(withheld >= 1, "{case}");
                assert!(uses(&world, "spell:kept_for_player") >= 1, "{case}");
            } else {
                // The search and the attack hook never offer it.
                assert_eq!(withheld, 0, "{case}");
            }
            assert_eq!(world.ai_stats().tactics_friendly_fire_refused, 0, "{case}");

            // Classic: the script throws it (the attack hook only attacks).
            let mut world = load(&m);
            let c = by_tag(&world, "SYN_M");
            let player = world.control().leader().unwrap();
            let item = grenade(&mut world, if party_pack { player } else { c });
            set(&mut world, PartyTactics::Classic);
            assert!(!kept_for_player(&world, c, BLAST, Some(item)));
            let events = run(&mut world, 400);
            if matches!(hook, Hook::Plain) {
                assert!(casts(&events, c).is_empty(), "{case} classic");
            } else {
                assert_eq!(
                    casts(&events, c).first().map(|t| t.0),
                    Some(BLAST),
                    "{case} classic"
                );
                assert!(world.item(item).is_none(), "{case} classic: spent");
            }
            assert_eq!(world.ai_stats().tactics_grenades_withheld, 0);
        }
    }
}

fn hook_name(hook: Hook) -> &'static str {
    match hook {
        Hook::Plain => "attack hook",
        Hook::QueryAtG => "search at an object",
        Hook::QueryAtGPlace => "search at G's place",
        Hook::QueryAtHPlace => "search at a place",
        Hook::DirectAtH => "script talent at an object",
        Hook::DirectAtHPlace => "script talent at a place",
    }
}

#[test]
fn a_known_area_power_is_still_used_and_the_grenade_kept_adr0056() {
    // The companion knows the power and the party holds a grenade of the
    // same row: under Smart the power is cast as the companion's own (the
    // friendly-fire rules still guard it), the grenade stays.
    for hook in [Hook::Plain, Hook::DirectAtH] {
        let m = clear(hook);
        let mut world = load(&m);
        let (c, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
        power(&mut world, c);
        let item = grenade(&mut world, c);
        set(&mut world, PartyTactics::Smart);
        let own = TalentUse {
            spell: BLAST,
            item: None,
            special: false,
        };
        assert_eq!(hostile_talents(&world, c), vec![own]);
        let events = run(&mut world, 400);
        let case = hook_name(hook);
        assert_eq!(casts(&events, c).first(), Some(&(BLAST, Some(h))), "{case}");
        assert!(world.item(item).is_some(), "{case}: the grenade is kept");
        assert_eq!(world.ai_stats().tactics_grenades_withheld, 0, "{case}");
    }
}

/// A Smart fight in which the companion holds a grenade and its script
/// reaches for it: the events, the AI counters and the snapshot.
fn grenade_fight(seed: u64) -> (TestModule, World) {
    let m = clear(Hook::DirectAtH);
    let mut world = m
        .load_seeded(
            ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
            seed,
        )
        .world;
    perception_common::engage_hostiles(&mut world);
    let c = by_tag(&world, "SYN_M");
    grenade(&mut world, c);
    set(&mut world, PartyTactics::Smart);
    (m, world)
}

#[test]
fn the_same_seed_gives_the_same_fight_without_grenades_adr0056() {
    let fight = |seed| {
        let (_, mut world) = grenade_fight(seed);
        let events = run(&mut world, 600);
        (events, world.ai_stats().clone(), world.snapshot())
    };
    let (e1, s1, n1) = fight(3);
    let (e2, s2, n2) = fight(3);
    assert!(s1.tactics_grenades_withheld > 0, "{s1:?}");
    assert_eq!(e1, e2);
    assert_eq!(s1, s2);
    assert_eq!(n1, n2);
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn bytes_of(world: &World) -> Vec<u8> {
    save_world(world, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

#[test]
fn a_fight_with_a_withheld_grenade_survives_a_save_and_restore_adr0056() {
    let (m, mut world) = grenade_fight(5);
    run(&mut world, 200);
    assert!(world.ai_stats().tactics_grenades_withheld > 0);
    let bytes = bytes_of(&world);
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let mut back = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&bytes),
        "byte for byte"
    );
    let ahead = run(&mut world, 600);
    let again = run(&mut back, 600);
    assert_eq!(ahead, again, "the restored fight goes on the same");
    assert_eq!(world.snapshot(), back.snapshot());
}

#[test]
fn filling_force_points_raises_the_maximum_to_match() {
    let m = module(Hook::Plain, (1.5, 1.5), (1.5, 6.5), None, vec![]);
    let mut world = load(&m);
    let c = by_tag(&world, "SYN_M");
    assert!(world.fill_force_points(c, 120));
    let sheet = world.sheet(c).expect("a creature sheet");
    assert_eq!((sheet.force_points, sheet.max_force_points), (120, 120));
    // A lower fill keeps the maximum; a negative one is none.
    assert!(world.fill_force_points(c, -5));
    let sheet = world.sheet(c).expect("a creature sheet");
    assert_eq!((sheet.force_points, sheet.max_force_points), (0, 120));
}

#[test]
fn an_inert_creature_runs_no_script_of_its_own() {
    let m = module(Hook::Plain, (1.5, 1.5), (1.5, 6.5), None, vec![]);
    let runs = |inert: bool| {
        let mut world = load(&m);
        // The companion's perception hook (`syn_ff_notice`) is the only creature hook here.
        let c = by_tag(&world, "SYN_M");
        if inert {
            assert!(world.make_inert(c));
        }
        perception_common::run(&mut world, 600);
        world.script_stats().expect("scripts are on").runs
    };
    let (live, inert) = (runs(false), runs(true));
    assert!(inert < live, "runs: {live} live, {inert} inert");
    let mut world = load(&m);
    assert!(!world.make_inert(cotoroid_protocol::EntityId::new(9999, 0)));
}

// ---- decision 15: the creature the player controls takes orders only --------------

/// The companion, given the lead, with [`BLAST`] known; its own content AI
/// uses it on `SYN_H` on sight.
fn companion_leads(tactics: PartyTactics) -> (World, EntityId, EntityId) {
    let m = module(Hook::DirectAtH, (4.5, 1.5), (4.5, 5.0), None, vec![]);
    let mut world = load(&m);
    run(&mut world, 2);
    let (c, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
    power(&mut world, c);
    world.step(&[cmd(901, CoreCommand::SetLeader { actor: c })]);
    assert_eq!(world.control().leader(), Some(c));
    set(&mut world, tactics);
    (world, c, h)
}

#[test]
fn the_creature_the_player_controls_uses_no_talent_its_ai_chose_adr0056() {
    let (mut world, c, _) = companion_leads(PartyTactics::Smart);
    let events = run(&mut world, 400);
    assert!(casts(&events, c).is_empty(), "{:?}", casts(&events, c));
    assert!(world.ai_stats().tactics_leader_talents_withheld >= 1);
    assert!(uses(&world, "spell:leader_orders_only") >= 1);

    // Classic: the content's AI uses it, as before.
    let (mut world, c, h) = companion_leads(PartyTactics::Classic);
    let events = run(&mut world, 400);
    assert_eq!(casts(&events, c).first(), Some(&(BLAST, Some(h))));
    assert_eq!(world.ai_stats().tactics_leader_talents_withheld, 0);
}

#[test]
fn the_creature_the_player_controls_still_casts_what_the_player_orders_adr0056() {
    let (mut world, c, h) = companion_leads(PartyTactics::Smart);
    let (events, _) = world.step(&[cmd(
        902,
        CoreCommand::CastPower {
            actor: c,
            power: BLAST,
            target: h,
            queue: cotoroid_protocol::QueueMode::Replace,
        },
    )]);
    assert!(matches!(
        outcome(&events, 902),
        Some(CommandOutcome::Accepted { .. })
    ));
    let mut all = events;
    all.extend(run(&mut world, 200));
    assert_eq!(casts(&all, c).first(), Some(&(BLAST, Some(h))));
}
