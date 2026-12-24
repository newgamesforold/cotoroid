// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II item creation, the lab station and breakdown
//! (`items/crafting.rs`, `script/craft_routines.rs`, ADR-0065 and its
//! amendment 1; `specs/items.md` section
//! 18). Synthetic module and tables only; no game content.

use crate::combat_common::{self, cmd, creature, outcome, player};
use crate::items_common::uti;
use crate::k2_common;
use crate::scripts_common::{E, St, TestModule, act, call, d, s};
use crate::upgrades_common::plain;

use cotoroid_core::World;
use cotoroid_core::items::crafting::{
    POOL_MAX, breakdown_yield, confirm_cost_above, confirm_yield_above, create_cost, piece_value_of,
};
use cotoroid_core::items::upgrades::{InstalledUpgrade, ScreenMode};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_formats::gff::Value;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_ncs::ActionRegistry;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, CraftPiece, CraftRefusal, CraftScreenView,
    CraftStation, ItemId, Query, QueryResult, RejectReason, UpgradeRefusal,
};
use cotoroid_resources::GameId;
use cotoroid_save::native::NativeSave;

// ---- the synthetic tables ---------------------------------------------------------

/// The rows appended to the synthetic `baseitems.2da`, by offset from its
/// last row.
const GADGET: usize = 0;
const MEDKIT: usize = 1;
const COMPONENTS: usize = 2;
const CHEMICALS: usize = 3;
/// A base item whose `itemmultiplier` is 2.
const HEAVY: usize = 4;

/// The row number of an appended base item.
fn base(offset: usize) -> i32 {
    i32::try_from(cotoroid_rules::testing::baseitems().row_count() + offset).unwrap()
}

/// The synthetic `baseitems.2da` with `stacking`, `itemtype` and
/// `itemmultiplier` columns and five rows: a gadget and a medkit (stacks of
/// 10), the two pools' items (`itemtype` 51 and 50) and a heavy item
/// (multiplier 2).
fn baseitems() -> Vec<u8> {
    let mut t = cotoroid_rules::testing::baseitems();
    for c in ["stacking", "itemtype", "itemmultiplier", "itemclass"] {
        if t.column_index(c).is_none() {
            t.columns.push(c.into());
            for r in &mut t.rows {
                r.cells.push(if c == "stacking" {
                    Some("1".into())
                } else {
                    None
                });
            }
        }
    }
    let label = t.column_index("label").unwrap();
    let stacking = t.column_index("stacking").unwrap();
    let itemtype = t.column_index("itemtype").unwrap();
    let multiplier = t.column_index("itemmultiplier").unwrap();
    let class = t.column_index("itemclass").unwrap();
    let cols = t.column_count();
    for (name, stack, ty, mult) in [
        ("Gadget", "10", None, None),
        ("Medkit", "10", None, None),
        ("Components", "15000", Some("51"), None),
        ("Chemicals", "15000", Some("50"), None),
        ("Heavy", "10", None, Some("2.0")),
    ] {
        let mut cells = vec![None; cols];
        cells[label] = Some(name.into());
        cells[stacking] = Some(stack.into());
        cells[itemtype] = ty.map(Into::into);
        cells[multiplier] = mult.map(Into::into);
        cells[class] = (name == "Gadget").then(|| "I_Gadget".into());
        t.push_row(cells);
    }
    t.to_binary().unwrap()
}

/// The synthetic `skills.2da` grown to eight rows (rows 1, 2 and 7 are used:
/// Demolitions, Repair and Treat Injury of the synthetic declarations),
/// every one usable untrained.
fn skills() -> Vec<u8> {
    let mut t = cotoroid_rules::testing::skills();
    let first = t.rows[0].cells.clone();
    let label = t.column_index("label").unwrap();
    let constant = t.column_index("constant").unwrap();
    while t.row_count() < 8 {
        let mut cells = first.clone();
        let i = t.row_count();
        cells[label] = Some(format!("Skill{i}"));
        cells[constant] = Some(format!("S_X{i}"));
        t.push_row(cells);
    }
    t.to_binary().unwrap()
}

/// Recipe rows of the synthetic `itemcreate.2da`.
const KIT: u16 = 0;
const RARE: u16 = 1;
const STIM_OLD: u16 = 2;
const GHOST: u16 = 3;
const ALIAS: u16 = 4;

fn cells(v: &[&str]) -> Vec<Option<String>> {
    v.iter()
        .map(|c| (*c != "****").then(|| (*c).to_owned()))
        .collect()
}

fn itemcreate() -> Vec<u8> {
    let cols = [
        "label",
        "skill",
        "group",
        "level",
        "align",
        "base_skill",
        "dunno",
        "overridetag",
    ];
    let mut t = TwoDa::new(cols.map(str::to_owned).to_vec());
    for r in [
        // A kit: rank 2 in skill 1, group 1.
        ["syn_kit", "2", "1", "0", "0", "1", "0", "****"],
        // A rare kit: rank 6 in skill 1.
        ["syn_rare", "6", "2", "0", "0", "1", "0", "****"],
        // A Treat Injury row of the workbench table: the workbench lists it
        // (the lab is `chemicalcreate.2da`'s).
        ["syn_stim", "2", "3", "0", "0", "7", "0", "****"],
        // A recipe whose template the content lacks.
        ["syn_ghost", "0", "0", "0", "0", "0", "0", "****"],
        // A recipe that resolves by its override tag.
        ["syn_ignored", "2", "1", "0", "0", "1", "0", "SYN_KIT"],
    ] {
        t.push_row(cells(&r));
    }
    t.to_binary().unwrap()
}

/// Rows of the synthetic `chemicalcreate.2da`.
const STIM: u16 = 0;
const PART: u16 = 1;
const MINE: u16 = 2;

fn chemicalcreate() -> Vec<u8> {
    let mut t = TwoDa::new(
        ["label", "skilllevel", "group", "base_skill"]
            .map(str::to_owned)
            .to_vec(),
    );
    for r in [
        // Treat Injury, group 1.
        ["syn_stim", "2", "1", "7"],
        // Group 5: skipped by the lab.
        ["syn_part", "0", "5", "7"],
        // Demolitions, group 2.
        ["syn_mine", "3", "2", "1"],
    ] {
        t.push_row(cells(&r));
    }
    t.to_binary().unwrap()
}

/// An override table (its name starts with `itemcreate`): one recipe.
fn itemcreate_override() -> Vec<u8> {
    let mut t = TwoDa::new(
        ["label", "skill", "group", "base_skill", "overridetag"]
            .map(str::to_owned)
            .to_vec(),
    );
    t.push_row(cells(&["syn_rare", "0", "0", "0", "****"]));
    t.to_binary().unwrap()
}

fn table_of<const C: usize, const R: usize>(cols: [&str; C], rows: [[&str; C]; R]) -> Vec<u8> {
    let mut t = TwoDa::new(cols.map(str::to_owned).to_vec());
    for r in rows {
        t.push_row(cells(&r));
    }
    t.to_binary().unwrap()
}

fn recipe_uti(resref: &str, base_item: i32, cost: u32) -> Vec<u8> {
    uti(
        resref,
        vec![
            ("BaseItem", Value::Int(base_item)),
            ("Cost", Value::Dword(cost)),
            ("StackSize", Value::Word(1)),
            ("Identified", Value::Byte(1)),
            ("Tag", Value::ExoString(resref.to_ascii_uppercase())),
        ],
    )
}

/// The combat module with the crafting tables and the recipe templates; no
/// `itemcreate.2da` when `recipes` is false.
fn content(recipes: bool) -> TestModule {
    let mut m = combat_common::module();
    m.file("baseitems.2da", baseitems());
    m.file("skills.2da", skills());
    if recipes {
        m.file("itemcreate.2da", itemcreate());
        m.file("chemicalcreate.2da", chemicalcreate());
        m.file("itemcreatesyn.2da", itemcreate_override());
        // Only to have the pool items' templates read at module load.
        m.file(
            "itemcreatepool.2da",
            table_of(
                ["label", "skill", "group", "base_skill"],
                [["syn_comp", "99", "0", "0"], ["syn_chem", "99", "0", "0"]],
            ),
        );
    }
    m.file("syn_kit.uti", recipe_uti("syn_kit", base(GADGET), 250));
    m.file("syn_rare.uti", recipe_uti("syn_rare", base(GADGET), 1_000));
    m.file("syn_stim.uti", recipe_uti("syn_stim", base(MEDKIT), 150));
    m.file("syn_mine.uti", recipe_uti("syn_mine", base(MEDKIT), 400));
    m.file("syn_part.uti", recipe_uti("syn_part", base(MEDKIT), 80));
    // The items of the two pools.
    m.file("syn_comp.uti", recipe_uti("syn_comp", base(COMPONENTS), 0));
    m.file("syn_chem.uti", recipe_uti("syn_chem", base(CHEMICALS), 0));
    m
}

/// Sets the player's ranks in skills 1, 2 and 7 (Repair is row 2 of the
/// synthetic declarations, Treat Injury row 7; skill 1 also gets the
/// Dexterity modifier of its row).
fn set_ranks(w: &mut World, skill1: i32, repair: i32, skill7: i32) {
    w.test_edit_sheet(player(), |s| {
        if s.progression.skills.len() < 8 {
            s.progression.skills.resize(8, 0);
        }
        s.progression.skills[1] = skill1;
        s.progression.skills[2] = repair;
        s.progression.skills[7] = skill7;
    });
}

fn world_of(m: &TestModule, game: GameId) -> World {
    let mut w = combat_common::load(m, 1);
    w.set_game_for_test(game);
    set_ranks(&mut w, 2, 0, 2);
    w
}

fn k2_world() -> World {
    world_of(&content(true), GameId::K2)
}

fn open(w: &mut World, station: CraftStation) {
    open_mode(
        w,
        ScreenMode {
            station,
            ..ScreenMode::default()
        },
    );
}

fn open_mode(w: &mut World, mode: ScreenMode) {
    assert!(w.test_show_screen_mode(None, mode));
    w.step(&[]);
    assert!(w.upgrade_screen_open());
}

fn give(w: &mut World, base_item: i32, stack: u32, value: u32) -> ItemId {
    let mut it = plain(base_item, None, Vec::new(), player());
    it.stack_size = stack;
    it.value = value;
    w.add_item(it).unwrap()
}

/// Gives the party `n` units of a pool by the path a pickup takes (a
/// transfer from a creature that is not in the party): the item becomes pool
/// units.
fn give_pool(w: &mut World, piece: CraftPiece, n: u32) {
    let (base_item, template) = if piece == CraftPiece::Components {
        (base(COMPONENTS), "syn_comp")
    } else {
        (base(CHEMICALS), "syn_chem")
    };
    let mut it = plain(base_item, Some(template), Vec::new(), creature());
    it.stack_size = n;
    let id = w.add_item(it).unwrap();
    w.transfer_item(id, player()).unwrap();
    assert!(w.items().get(id).is_none(), "absorbed, not kept");
}

fn view(w: &World) -> Option<CraftScreenView> {
    match &w.query(&[Query::CraftScreen])[0] {
        QueryResult::CraftScreen(v) => v.clone(),
        other => panic!("{other:?}"),
    }
}

fn run(w: &mut World, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = w.step(&[cmd(90, body)]);
    (outcome(&events, 90).expect("result"), events)
}

fn accepted(w: &mut World, body: CoreCommand) -> Vec<CoreEvent> {
    let (o, events) = run(w, body);
    assert_eq!(o, CommandOutcome::Accepted { action: None }, "{events:?}");
    events
}

fn refused(w: &mut World, body: CoreCommand) -> RejectReason {
    match run(w, body).0 {
        CommandOutcome::Rejected(r) => r,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn craft(recipe: u16) -> CoreCommand {
    CoreCommand::CraftItem {
        actor: player(),
        recipe,
    }
}

fn breakdown(item: ItemId) -> CoreCommand {
    CoreCommand::BreakDownItem {
        actor: player(),
        item,
    }
}

fn pool(w: &World, piece: CraftPiece) -> u32 {
    w.craft_piece_count(piece)
}

fn hit_dice(w: &World) -> i32 {
    w.sheet(player()).unwrap().hit_dice()
}

// ---- pools ----------------------------------------------------------------------

#[test]
fn a_components_item_that_reaches_the_party_becomes_pool_units_and_is_told() {
    // CreateItemOnObject of a Components and a Chemicals template on the
    // player, from a script.
    let first_pc = || call("GetFirstPC", vec![]);
    let mut w = scripted(vec![
        d(
            "CreateItemOnObject",
            vec![s("syn_comp"), first_pc(), E::I(40)],
        ),
        d(
            "CreateItemOnObject",
            vec![s("syn_chem"), first_pc(), E::I(7)],
        ),
    ]);
    let mut told: Vec<(CraftPiece, u32, i64)> = Vec::new();
    for _ in 0..80 {
        let (events, _) = w.step(&[]);
        told.extend(events.iter().filter_map(|e| match e {
            CoreEvent::CraftPiecesChanged {
                piece,
                pieces,
                delta,
                ..
            } => Some((*piece, *pieces, *delta)),
            _ => None,
        }));
    }
    assert_eq!(
        told,
        [
            (CraftPiece::Components, 40, 40),
            (CraftPiece::Chemicals, 7, 7)
        ]
    );
    assert_eq!(pool(&w, CraftPiece::Components), 40);
    assert_eq!(pool(&w, CraftPiece::Chemicals), 7);
    // No pack item is left behind.
    assert!(w.inventory_of(player()).iter().all(|id| {
        let b = w.items().get(*id).unwrap().base_item;
        b != base(COMPONENTS) && b != base(CHEMICALS)
    }));
}

#[test]
fn an_item_made_on_a_party_member_is_absorbed_too() {
    let mut w = k2_world();
    let r = w.create_item_on("syn_comp", player(), 33);
    assert_eq!(r, Err(cotoroid_core::items::ItemRefusal::CreditsAbsorbed));
    assert_eq!(pool(&w, CraftPiece::Components), 33);
    // Made on a creature that is not in the party it stays an item.
    assert!(w.create_item_on("syn_comp", creature(), 5).is_ok());
    assert_eq!(pool(&w, CraftPiece::Components), 33);
}

#[test]
fn a_pool_item_moved_to_a_party_member_is_absorbed_too() {
    let mut w = k2_world();
    let mut it = plain(base(COMPONENTS), Some("syn_comp"), Vec::new(), creature());
    it.stack_size = 25;
    let id = w.add_item(it).unwrap();
    assert!(w.transfer_item(id, player()).is_ok());
    assert_eq!(pool(&w, CraftPiece::Components), 25);
    assert!(w.items().get(id).is_none(), "the item is destroyed");
    // A creature that is not in the party keeps it as an item.
    let mut it = plain(base(COMPONENTS), Some("syn_comp"), Vec::new(), player());
    it.stack_size = 5;
    let id = w.add_item(it).unwrap();
    assert!(w.transfer_item(id, creature()).is_ok());
    assert_eq!(pool(&w, CraftPiece::Components), 25, "not a party creature");
}

#[test]
fn the_pools_clamp_at_the_cap() {
    let mut w = k2_world();
    give_pool(&mut w, CraftPiece::Chemicals, 999_999_990);
    give_pool(&mut w, CraftPiece::Chemicals, 500);
    assert_eq!(pool(&w, CraftPiece::Chemicals), POOL_MAX);
    assert_eq!(POOL_MAX, 999_999_999);
}

#[test]
fn piece_value_is_zero_for_plot_and_follows_the_base_item_multiplier() {
    let mut w = k2_world();
    let plain_item = give(&mut w, base(GADGET), 1, 100);
    let heavy = give(&mut w, base(HEAVY), 1, 100);
    let free = give(&mut w, base(GADGET), 1, 0);
    let mut plot = plain(base(GADGET), None, Vec::new(), player());
    plot.plot = true;
    plot.value = 900;
    let plot = w.add_item(plot).unwrap();
    assert_eq!(w.item_piece_value(plain_item), 100);
    assert_eq!(w.item_piece_value(heavy), 200, "100 * 2.0");
    assert_eq!(w.item_piece_value(free), 1, "at least 1");
    assert_eq!(w.item_piece_value(plot), 0, "plot items are worth 0");
    assert_eq!(piece_value_of(100, 2000, false), 200);
}

// ---- recipes, stations, availability ------------------------------------------

#[test]
fn the_workbench_reads_its_table_and_an_override_tag_resolves_the_template() {
    let mut w = k2_world();
    open(&mut w, CraftStation::Workbench);
    let v = view(&w).expect("a view");
    assert_eq!(v.station, CraftStation::Workbench);
    assert_eq!(v.piece, CraftPiece::Components);
    let rows: Vec<u16> = v.recipes.iter().map(|r| r.recipe).collect();
    assert_eq!(rows, [KIT, RARE, STIM_OLD, GHOST, ALIAS]);
    let kit = &v.recipes[0];
    assert_eq!(kit.template, "syn_kit");
    assert_eq!((kit.skill, kit.rank, kit.group), (1, 2, 1));
    assert_eq!(kit.base_item, base(GADGET));
    assert!(kit.template_known);
    let alias = &v.recipes[4];
    assert_eq!(alias.template, "syn_kit", "overridetag wins over label");
    let ghost = &v.recipes[3];
    assert!(!ghost.template_known);
    assert_eq!(ghost.base_item, -1);

    // (ADR-0065 amendment 2) A recipe of an upgrade tells the slots it fits.
    assert_eq!(kit.upgrade_type, None);
    let mut m = content(true);
    m.file(
        "upgrade.2da",
        table_of(
            ["label", "template", "upgradetype"],
            [["Other", "syn_other", "1"], ["Kit", "SYN_KIT", "3"]],
        ),
    );
    let mut w = world_of(&m, GameId::K2);
    open(&mut w, CraftStation::Workbench);
    let v = view(&w).expect("a view");
    let types: Vec<Option<u8>> = v.recipes.iter().map(|r| r.upgrade_type).collect();
    assert_eq!(types, [Some(3), None, None, None, Some(3)]);

    // Without the table there are no recipes.
    let mut w = world_of(&content(false), GameId::K2);
    open(&mut w, CraftStation::Workbench);
    let v = view(&w).expect("a view");
    assert!(v.recipes.is_empty());
}

#[test]
fn the_lab_reads_chemicalcreate_skips_group_five_and_uses_its_own_skill_column() {
    let mut w = k2_world();
    open(&mut w, CraftStation::LabStation);
    let v = view(&w).expect("a view");
    assert_eq!(v.station, CraftStation::LabStation);
    assert_eq!(v.piece, CraftPiece::Chemicals);
    let rows: Vec<(u16, i32, i32)> = v
        .recipes
        .iter()
        .map(|r| (r.recipe, r.skill, r.rank))
        .collect();
    assert_eq!(
        rows,
        [(STIM, 7, 2), (MINE, 1, 3)],
        "row {PART} (group 5) is skipped"
    );
    // The lab never upgrades.
    assert_eq!(
        refused(
            &mut w,
            CoreCommand::RemoveUpgrade {
                actor: player(),
                host: ItemId(1),
                slot: 0,
            }
        ),
        RejectReason::CannotUpgrade(UpgradeRefusal::UpgradesDisabled)
    );
}

#[test]
fn availability_follows_the_best_party_skill() {
    let mut w = k2_world();
    open(&mut w, CraftStation::Workbench);
    let met = |w: &World| -> Vec<bool> {
        view(w)
            .unwrap()
            .recipes
            .iter()
            .map(|r| r.skill_met)
            .collect()
    };
    // The leader alone: skill 1 at 2, skill 7 at 2.
    assert_eq!(met(&w), [true, false, true, true, true]);
    set_ranks(&mut w, 6, 0, 2);
    assert_eq!(met(&w), [true, true, true, true, true]);
}

/// A K2 world whose module-load script runs `body` one second in (after the
/// test has filled the pack).
fn scripted(body: Vec<St>) -> World {
    let nss = craft_nss();
    let reg = ActionRegistry::from_nss_bytes(&nss).unwrap();
    let mut m = content(true);
    m.file("nwscript.nss", nss);
    m.script_for(
        &reg,
        "t_load",
        vec![d("DelayCommand", vec![E::F(1.0), act(body)])],
    )
    .on_module_load("t_load");
    world_of(&m, GameId::K2)
}

#[test]
fn a_party_member_with_the_better_skill_counts() {
    let mut w = scripted(vec![d(
        "AddPartyMember",
        vec![E::I(2), call("GetObjectByTag", vec![s("SYN_CREATURE")])],
    )]);
    for _ in 0..80 {
        w.step(&[]);
    }
    assert!(w.control().in_party(creature()), "the creature joined");
    w.test_edit_sheet(creature(), |sh| {
        if sh.progression.skills.len() < 8 {
            sh.progression.skills.resize(8, 0);
        }
        sh.progression.skills[1] = 9;
    });
    open(&mut w, CraftStation::Workbench);
    let v = view(&w).unwrap();
    let rare = v.recipes.iter().find(|r| r.recipe == RARE).unwrap();
    assert!(rare.skill_met, "rank 9 in the party meets rank 6");
    assert_eq!(w.best_party_skill(1), 9);
}

// ---- cost, yield, confirmation --------------------------------------------------

#[test]
fn the_cost_is_a_twentieth_of_the_piece_value_at_the_workbench_and_half_at_the_lab() {
    let mut w = k2_world();
    open(&mut w, CraftStation::Workbench);
    let v = view(&w).unwrap();
    let costs: Vec<u32> = v.recipes.iter().map(|r| r.cost).collect();
    // 250 -> 12, 1,000 -> 50, 150 -> 7, an unknown template (value 0) -> 1.
    assert_eq!(costs, [12, 50, 7, 1, 12]);
    assert_eq!(create_cost(CraftStation::Workbench, 250), 12);
    assert!(v.recipes.iter().all(|r| !r.affordable));
    give_pool(&mut w, CraftPiece::Components, 12);
    let affordable: Vec<bool> = view(&w)
        .unwrap()
        .recipes
        .iter()
        .map(|r| r.affordable)
        .collect();
    assert_eq!(affordable, [true, false, true, true, true]);
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });
    open(&mut w, CraftStation::LabStation);
    let costs: Vec<u32> = view(&w).unwrap().recipes.iter().map(|r| r.cost).collect();
    // syn_stim 150 -> 75, syn_mine 400 -> 200.
    assert_eq!(costs, [75, 200]);
}

#[test]
fn the_view_gives_the_confirmation_thresholds_from_the_crafters_hit_dice() {
    let mut w = k2_world();
    open(&mut w, CraftStation::Workbench);
    let hd = hit_dice(&w);
    let v = view(&w).unwrap();
    assert_eq!(v.confirm_cost_above, confirm_cost_above(hd));
    assert_eq!(v.confirm_yield_above, confirm_yield_above(hd));
    assert_eq!(v.confirm_cost_above, u32::try_from(hd).unwrap() * 50);
    // The kit costs 12, the rare kit 50: flagged exactly when above.
    for r in &v.recipes {
        assert_eq!(
            r.needs_confirm,
            r.cost > v.confirm_cost_above,
            "{}",
            r.recipe
        );
    }
    // A big item gives more than the cap allows without asking.
    let rich = give(&mut w, base(GADGET), 1, 100_000);
    set_ranks(&mut w, 2, 20, 2);
    let v = view(&w).unwrap();
    let b = v.breakdown.iter().find(|b| b.item.item == rich).unwrap();
    assert_eq!(b.gives, 5_000);
    assert!(b.needs_confirm);
    assert!(v.confirm_yield_above <= 250);
}

// ---- making --------------------------------------------------------------------------

#[test]
fn crafting_spends_the_pool_and_puts_the_item_in_the_pack() {
    let mut w = k2_world();
    give_pool(&mut w, CraftPiece::Components, 20);
    open(&mut w, CraftStation::Workbench);
    let events = accepted(&mut w, craft(KIT));
    let made = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::ItemCrafted {
                recipe,
                item,
                piece,
                spent,
                station,
                ..
            } => {
                assert_eq!(*recipe, KIT);
                assert_eq!(*piece, CraftPiece::Components);
                assert_eq!(*station, CraftStation::Workbench);
                assert_eq!(*spent, 12);
                Some(*item)
            }
            _ => None,
        })
        .expect("crafted");
    assert_eq!(
        w.items().get(made).unwrap().template.as_deref(),
        Some("syn_kit")
    );
    assert!(w.inventory_of(player()).contains(&made));
    assert_eq!(pool(&w, CraftPiece::Components), 8);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::CraftPiecesChanged {
            pieces: 8,
            delta: -12,
            ..
        }
    )));
    assert!(events.iter().any(
        |e| matches!(e, CoreEvent::ItemsChanged { holders, .. } if holders.contains(&player()))
    ));
}

#[test]
fn crafting_is_refused_when_short_of_pieces_rank_or_template() {
    let mut w = k2_world();
    // No screen.
    assert_eq!(refused(&mut w, craft(KIT)), RejectReason::NoUpgradeScreen);
    open(&mut w, CraftStation::Workbench);
    let no = |r| RejectReason::CannotCraft(r);
    assert_eq!(
        refused(&mut w, craft(KIT)),
        no(CraftRefusal::NotEnoughPieces)
    );
    give_pool(&mut w, CraftPiece::Components, 100);
    assert_eq!(refused(&mut w, craft(RARE)), no(CraftRefusal::SkillTooLow));
    assert_eq!(refused(&mut w, craft(77)), no(CraftRefusal::NoSuchRecipe));
    assert_eq!(
        refused(&mut w, craft(GHOST)),
        no(CraftRefusal::TemplateUnavailable)
    );
    // A refusal spends nothing.
    assert_eq!(pool(&w, CraftPiece::Components), 100);
    set_ranks(&mut w, 6, 0, 2);
    accepted(&mut w, craft(RARE));
    assert_eq!(pool(&w, CraftPiece::Components), 50);
}

#[test]
fn the_lab_station_spends_chemicals_and_not_components() {
    let mut w = k2_world();
    give_pool(&mut w, CraftPiece::Components, 500);
    open(&mut w, CraftStation::LabStation);
    let no = |r| RejectReason::CannotCraft(r);
    assert_eq!(
        refused(&mut w, craft(STIM)),
        no(CraftRefusal::NotEnoughPieces)
    );
    // Row 1 is group 5: not a recipe of the lab.
    assert_eq!(refused(&mut w, craft(PART)), no(CraftRefusal::NoSuchRecipe));
    give_pool(&mut w, CraftPiece::Chemicals, 100);
    accepted(&mut w, craft(STIM));
    assert_eq!(pool(&w, CraftPiece::Chemicals), 25);
    assert_eq!(pool(&w, CraftPiece::Components), 500);
    // Demolitions row: rank 3 in skill 1 (the value is the rank plus the
    // Dexterity modifier of the row, 2).
    give_pool(&mut w, CraftPiece::Chemicals, 500);
    set_ranks(&mut w, 0, 0, 2);
    assert_eq!(refused(&mut w, craft(MINE)), no(CraftRefusal::SkillTooLow));
    set_ranks(&mut w, 1, 0, 2);
    accepted(&mut w, craft(MINE));
    assert_eq!(pool(&w, CraftPiece::Chemicals), 525 - 200);
}

// ---- breaking down ----------------------------------------------------------------

#[test]
fn breakdown_yield_scales_with_the_best_repair_skill_and_destroys_one_unit() {
    let mut w = k2_world();
    let gadget = give(&mut w, base(GADGET), 2, 1_000);
    open(&mut w, CraftStation::Workbench);
    // Repair 0: the floor of 1.
    let v = view(&w).unwrap();
    let listed: Vec<(ItemId, u32)> = v.breakdown.iter().map(|b| (b.item.item, b.gives)).collect();
    assert_eq!(
        listed,
        [(gadget, breakdown_yield(CraftStation::Workbench, 1_000, 0))]
    );
    assert_eq!(listed[0].1, 1);
    set_ranks(&mut w, 2, 4, 2);
    // The value of the skill is the rank plus the row's ability modifier.
    let rank = w.best_party_skill(2);
    assert!((4..20).contains(&rank), "{rank}");
    let gives = view(&w).unwrap().breakdown[0].gives;
    let expected = 50 * u32::try_from(rank).unwrap() / 20;
    assert_eq!(gives, expected, "50 * {rank} / 20");
    let events = accepted(&mut w, breakdown(gadget));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ItemBrokenDown { item, gained, piece: CraftPiece::Components, .. }
            if *item == gadget && *gained == expected
    )));
    assert_eq!(w.items().get(gadget).unwrap().stack_size, 1);
    assert_eq!(pool(&w, CraftPiece::Components), expected);
    set_ranks(&mut w, 2, 40, 2);
    accepted(&mut w, breakdown(gadget));
    assert!(w.items().get(gadget).is_none());
    assert_eq!(
        pool(&w, CraftPiece::Components),
        expected + 50,
        "rank 20 and up gives the whole 50"
    );
}

#[test]
fn the_lab_breaks_down_only_items_of_its_table_into_chemicals() {
    let mut w = k2_world();
    // An item made from a lab row's template.
    let mut stim = plain(base(MEDKIT), Some("syn_stim"), Vec::new(), player());
    stim.value = 150;
    let stim = w.add_item(stim).unwrap();
    // A group 5 row's template is not the lab's.
    let mut part = plain(base(MEDKIT), Some("syn_part"), Vec::new(), player());
    part.value = 80;
    let part = w.add_item(part).unwrap();
    let gadget = give(&mut w, base(GADGET), 1, 500);
    set_ranks(&mut w, 2, 0, 20);
    open(&mut w, CraftStation::LabStation);
    let v = view(&w).unwrap();
    let listed: Vec<(ItemId, u32)> = v.breakdown.iter().map(|b| (b.item.item, b.gives)).collect();
    assert_eq!(listed, [(stim, 75)], "150 / 2 at Treat Injury 20");
    accepted(&mut w, breakdown(stim));
    assert_eq!(pool(&w, CraftPiece::Chemicals), 75);
    let no = |r| RejectReason::CannotCraft(r);
    assert_eq!(
        refused(&mut w, breakdown(part)),
        no(CraftRefusal::WrongItemStation)
    );
    assert_eq!(
        refused(&mut w, breakdown(gadget)),
        no(CraftRefusal::WrongItemStation)
    );
}

#[test]
fn plot_upgraded_and_foreign_items_are_not_broken() {
    let mut w = k2_world();
    let no = |r| RejectReason::CannotCraft(r);
    let mut plot = plain(base(GADGET), None, Vec::new(), player());
    plot.plot = true;
    plot.value = 500;
    let plot = w.add_item(plot).unwrap();
    let mut upgraded = plain(base(GADGET), None, Vec::new(), player());
    upgraded.value = 500;
    let host = upgraded.location;
    upgraded.upgrades.push(InstalledUpgrade {
        row: 0,
        item: Box::new(plain(base(GADGET), None, Vec::new(), host.owner())),
    });
    let upgraded = w.add_item(upgraded).unwrap();
    let mut theirs = plain(base(GADGET), None, Vec::new(), creature());
    theirs.value = 500;
    let theirs = w.add_item(theirs).unwrap();
    open(&mut w, CraftStation::Workbench);
    assert_eq!(refused(&mut w, breakdown(plot)), no(CraftRefusal::PlotItem));
    assert_eq!(
        refused(&mut w, breakdown(upgraded)),
        no(CraftRefusal::HasUpgrades)
    );
    assert_eq!(
        refused(&mut w, breakdown(theirs)),
        no(CraftRefusal::NotPossessed)
    );
    assert_eq!(
        refused(&mut w, breakdown(ItemId(9_999))),
        no(CraftRefusal::NoSuchItem)
    );
    assert!(view(&w).unwrap().breakdown.is_empty());
}

// ---- the screen request -------------------------------------------------------

#[test]
fn creation_disabled_refuses_making_and_breaking_and_upgrade_disabled_refuses_upgrading() {
    let mut w = k2_world();
    give_pool(&mut w, CraftPiece::Components, 90);
    let gadget = give(&mut w, base(GADGET), 1, 500);
    open_mode(
        &mut w,
        ScreenMode {
            creation_disabled: true,
            ..ScreenMode::default()
        },
    );
    let no = RejectReason::CannotCraft(CraftRefusal::CreationDisabled);
    assert_eq!(refused(&mut w, craft(KIT)), no);
    assert_eq!(refused(&mut w, breakdown(gadget)), no);
    assert!(view(&w).unwrap().creation_disabled);
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });
    open_mode(
        &mut w,
        ScreenMode {
            upgrade_disabled: true,
            ..ScreenMode::default()
        },
    );
    assert_eq!(
        refused(
            &mut w,
            CoreCommand::InstallUpgrade {
                actor: player(),
                host: gadget,
                slot: 0,
                upgrade: gadget,
            }
        ),
        RejectReason::CannotUpgrade(UpgradeRefusal::UpgradesDisabled)
    );
    accepted(&mut w, craft(KIT));
}

/// The synthetic declarations with KotOR II's `ShowUpgradeScreen` and the
/// crafting routines (the getters declared with no parameter, as the
/// original's `nwscript.nss` does).
fn craft_nss() -> Vec<u8> {
    let text = String::from_utf8(k2_common::nss()).unwrap();
    let old = "void ShowUpgradeScreen(object oItem = OBJECT_INVALID);";
    assert!(text.contains(old));
    let mut text = text.replace(
        old,
        "void ShowUpgradeScreen(object oItem = OBJECT_INVALID, object oCharacter = OBJECT_INVALID, int nDisableItemCreation = FALSE, int nDisableUpgrade = FALSE, string sOverride2DA = \"\");",
    );
    text.push_str(
        "
int GetItemComponent( );
int GetItemComponentPieceValue( );
void ShowChemicalUpgradeScreen(object oCharacter );
int GetChemicals( );
int GetChemicalPieceValue( );
",
    );
    text.into_bytes()
}

fn log(w: &World) -> Vec<String> {
    w.scripts()
        .unwrap()
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect()
}

fn print_int(routine: &'static str) -> St {
    d(
        "PrintString",
        vec![call("IntToString", vec![call(routine, vec![])])],
    )
}

#[test]
fn the_getters_alias_gold_and_answer_the_chemical_pool() {
    let mut w = scripted(vec![
        print_int("GetItemComponent"),
        print_int("GetItemComponentPieceValue"),
        print_int("GetChemicals"),
        print_int("GetChemicalPieceValue"),
    ]);
    give_pool(&mut w, CraftPiece::Components, 7);
    give_pool(&mut w, CraftPiece::Chemicals, 4);
    for _ in 0..80 {
        w.step(&[]);
    }
    // The caller is the module: not a party creature, so GetGold's 0, and 0
    // for an operand that is no item.
    assert_eq!(log(&w), ["0", "0", "0", "0"]);
}

#[test]
fn a_recipe_has_the_icon_of_the_item_it_makes() {
    let w = k2_world();
    assert_eq!(
        w.template_icon_resref("SYN_KIT").as_deref(),
        Some("ii_gadget_001")
    );
    // No item class, and no such template: no icon.
    assert_eq!(w.template_icon_resref("syn_stim"), None);
    assert_eq!(w.template_icon_resref("syn_none"), None);
}

#[test]
fn the_show_routines_reach_the_screen_request() {
    let first_pc = || call("GetFirstPC", vec![]);
    // KotOR II's ShowUpgradeScreen with item creation off.
    let mut w = scripted(vec![d(
        "ShowUpgradeScreen",
        vec![E::Invalid, first_pc(), E::I(1), E::I(0), s("")],
    )]);
    let mut opened = Vec::new();
    for _ in 0..80 {
        let (events, _) = w.step(&[]);
        opened.extend(events.into_iter().filter_map(|e| match e {
            CoreEvent::UpgradeScreenOpened {
                station,
                creation_disabled,
                upgrade_disabled,
                ..
            } => Some((station, creation_disabled, upgrade_disabled)),
            _ => None,
        }));
    }
    assert_eq!(opened, [(CraftStation::Workbench, true, false)]);
    assert_eq!(
        w.upgrade_screen_mode(),
        Some(ScreenMode {
            station: CraftStation::Workbench,
            creation_disabled: true,
            upgrade_disabled: false,
            override_table: None,
            character: Some(player()),
        }),
        "oCharacter is stored with the screen"
    );

    // Upgrading off and an override table (a name the profile has).
    let mut w = scripted(vec![d(
        "ShowUpgradeScreen",
        vec![E::Invalid, first_pc(), E::I(0), E::I(1), s("ItemCreateSyn")],
    )]);
    for _ in 0..80 {
        w.step(&[]);
    }
    let mode = w.upgrade_screen_mode().unwrap();
    assert!(mode.upgrade_disabled && !mode.creation_disabled);
    assert_eq!(mode.override_table.as_deref(), Some("itemcreatesyn"));
    let v = view(&w).unwrap();
    let rows: Vec<(u16, &str)> = v
        .recipes
        .iter()
        .map(|r| (r.recipe, r.template.as_str()))
        .collect();
    assert_eq!(rows, [(0, "syn_rare")], "the override replaces itemcreate");
    // An override the profile does not have lists nothing.
    let mut w = scripted(vec![d(
        "ShowUpgradeScreen",
        vec![
            E::Invalid,
            first_pc(),
            E::I(0),
            E::I(0),
            s("itemcreatenone"),
        ],
    )]);
    for _ in 0..80 {
        w.step(&[]);
    }
    assert!(view(&w).unwrap().recipes.is_empty());

    // The lab station (ShowChemicalUpgradeScreen opens the lab).
    let mut w = scripted(vec![d("ShowChemicalUpgradeScreen", vec![first_pc()])]);
    for _ in 0..80 {
        w.step(&[]);
    }
    assert_eq!(
        w.upgrade_screen_mode(),
        Some(ScreenMode {
            station: CraftStation::LabStation,
            creation_disabled: false,
            upgrade_disabled: true,
            override_table: None,
            character: Some(player()),
        })
    );
    assert_eq!(view(&w).unwrap().station, CraftStation::LabStation);
}

// ---- KotOR I and saves ------------------------------------------------------------

#[test]
fn kotor_one_has_no_crafting() {
    // KotOR I's traits have no crafting: even with the tables, nothing crafts
    // and a Components item stays an item.
    let mut w = world_of(&content(true), GameId::K1);
    let kept = w.create_item_on("syn_comp", player(), 9);
    assert!(kept.is_ok(), "kept as an item in KotOR I");
    let gadget = give(&mut w, base(GADGET), 1, 500);
    assert!(w.test_show_upgrade_screen(None));
    let (events, _) = w.step(&[]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::UpgradeScreenOpened {
            station: CraftStation::Workbench,
            creation_disabled: false,
            upgrade_disabled: false,
            ..
        }
    )));
    assert_eq!(view(&w), None);
    assert_eq!(pool(&w, CraftPiece::Components), 0);
    let no = RejectReason::CannotCraft(CraftRefusal::NoCrafting);
    assert_eq!(refused(&mut w, craft(KIT)), no);
    assert_eq!(refused(&mut w, breakdown(gadget)), no);
    // The KotOR I shape of the screen's event and view is the one before.
    let json = serde_json::to_string(&w.upgrade_screen_view().unwrap()).unwrap();
    assert!(
        !json.contains("station") && !json.contains("disabled"),
        "{json}"
    );
}

#[test]
fn an_open_lab_station_and_the_pools_survive_a_save() {
    let m = content(true);
    let mut w = world_of(&m, GameId::K2);
    give_pool(&mut w, CraftPiece::Components, 31);
    give_pool(&mut w, CraftPiece::Chemicals, 17);
    open(&mut w, CraftStation::LabStation);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    restored.set_game_for_test(GameId::K2);
    assert_eq!(restored.upgrade_screen_mode(), w.upgrade_screen_mode());
    assert_eq!(pool(&restored, CraftPiece::Components), 31);
    assert_eq!(pool(&restored, CraftPiece::Chemicals), 17);
    // The recipes are read again from the profile (not saved).
    let v = view(&restored).unwrap();
    assert_eq!(v.recipes.len(), 2);
}

#[test]
fn a_world_without_pools_saves_no_pool_fields() {
    let w = k2_world();
    assert_eq!(pool(&w, CraftPiece::Components), 0);
    let json = serde_json::to_string(&cotoroid_core::stores::Commerce::default()).unwrap();
    assert!(
        !json.contains("components") && !json.contains("chemicals"),
        "{json}"
    );
}
