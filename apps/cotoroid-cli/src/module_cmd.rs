// SPDX-License-Identifier: GPL-3.0-or-later

//! `module load|path|far|run`: load a module into the core headlessly
//! (ADR-0010, `specs/module-loading.md`).
//!
//! * `module load <module> [--trace]` prints the counts of the load: area,
//!   rooms, GIT objects per kind, entities with and without a model, walkmesh
//!   faces per class, adjacency, unmatched edges and the entry point; with
//!   `--trace`, the provider of every resource read.
//! * `module path <module> [--from x,y[,z]] --to x,y[,z]` plans a path
//!   (millimetres; `--from` defaults to the entry point) and prints its
//!   length, corridor face count and corners.
//! * `module far <module> [--count N]` lists walkable points reachable from
//!   the entry point, farthest by path length first (face centroids), to pick
//!   path targets without looking at content.
//! * `module run <module> --ticks N --move T:x,y[,z] ...` runs the player
//!   through a fixed command script and prints the determinism hash: the
//!   pure-Rust reference for the Godot headless run.
//!
//! Output is counts, hashes, provider ids, resource names and millimetre
//! coordinates; no text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::script::{Globals, ScriptConfig, ScriptMode};
use cotoroid_core::{
    DialoguePlan, LoadOptions, LoadedModule, ScheduledCommand, World, number_commands,
    run_scheduled_keep, run_with_dialogue,
};
use cotoroid_core::{
    ManagerModuleSource, PlayerSpec, load_module_with_player, run_scheduled_forced,
    run_with_dialogue_forced,
};
use cotoroid_protocol::{CommandId, CoreCommand, FaceClass, Position};
use cotoroid_resources::{ContentProfile, ResRef, ResourceManager};

use crate::context::{ConfigArgs, load_from_cwd};
use crate::resources_cmd::stack_options;

/// What one run of a `module run` script gives: events with the final
/// snapshot and hash, the world, the replies sent, the prompts answered and
/// the commands the party driver sent.
type Executed = (
    cotoroid_core::RunReport,
    World,
    Vec<ScheduledCommand>,
    Vec<cotoroid_core::AnsweredPrompt>,
    Vec<ScheduledCommand>,
);

/// Arguments of `module`.
#[derive(Debug, Args)]
pub struct ModuleArgs {
    #[command(subcommand)]
    kind: ModuleKind,
}

#[derive(Debug, Subcommand)]
enum ModuleKind {
    /// Load a module into the core and print what was found.
    Load(LoadArgs),
    /// Plan a path on the module's walkmesh.
    Path(PathArgs),
    /// List reachable walkable points far from the entry point.
    Far(FarArgs),
    /// Run the player through a fixed command script; print the hash.
    Run(Box<RunArgs>),
    /// List the event-script hooks per object kind (resref names only).
    Scripts(ScriptsArgs),
}

#[derive(Debug, Args)]
struct Common {
    /// Module name (for example the stem of `modules/<name>.rim`).
    module: String,
    /// Seed of the world RNG.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

/// The module and seed of `module run`; with `--from-save` the save names
/// the module (ADR-0021).
#[derive(Debug, Args, Clone)]
struct RunCommon {
    /// Module name (for example the stem of `modules/<name>.rim`); omitted
    /// with `--from-save`.
    #[arg(required_unless_present_any = ["from_save", "from_cotoroid_save"])]
    module: Option<String>,
    /// Seed of the world RNG.
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// Start from an original save (its folder or its index id) instead of
    /// the module's content; the save supplies the player, so `--pc-*` is
    /// refused.
    #[arg(
        long = "from-save",
        value_name = "SAVE-DIR|SAVE-ID",
        conflicts_with = "module"
    )]
    from_save: Option<String>,
    /// Restore a Cotoroid save (ADR-0031) instead of loading a module: the
    /// save names the module and the tick, `--ticks` is the last tick to
    /// step, and the command flags are those of the run that saved (commands
    /// at ticks already stepped are not sent).
    #[arg(
        long = "from-cotoroid-save",
        value_name = "PATH",
        conflicts_with_all = ["module", "from_save"]
    )]
    from_cotoroid_save: Option<PathBuf>,
    /// With `--from-cotoroid-save`: a save made with other content (another
    /// mod set, profile or talk table) is brought forward onto this content
    /// instead of refused, unless saved state points into what changed
    /// (ADR-0031 amendment 26). Every item that differs is printed; the run
    /// is a new run, not the saved one's continuation.
    #[arg(long = "bring-forward", requires = "from_cotoroid_save")]
    bring_forward: bool,
}

impl RunCommon {
    fn common(&self) -> Common {
        Common {
            module: self.module.clone().unwrap_or_default(),
            seed: self.seed,
        }
    }
}

#[derive(Debug, Args)]
struct LoadArgs {
    #[command(flatten)]
    common: Common,
    /// Print the provider of every resource read.
    #[arg(long)]
    trace: bool,
    #[command(flatten)]
    pc: crate::module_sheet::PcFlags,
}

#[derive(Debug, Args)]
struct PathArgs {
    #[command(flatten)]
    common: Common,
    /// Start in millimetres `x,y[,z]` (default: the entry point).
    #[arg(long, value_name = "X,Y[,Z]")]
    from: Option<String>,
    /// Goal in millimetres `x,y[,z]` (z is a height hint; default: start z).
    #[arg(long, value_name = "X,Y[,Z]")]
    to: String,
}

#[derive(Debug, Args)]
struct FarArgs {
    #[command(flatten)]
    common: Common,
    /// How many points to list.
    #[arg(long, default_value_t = 2)]
    count: usize,
}

/// The `--difficulty` word.
fn parse_difficulty(text: &str) -> Result<cotoroid_protocol::Difficulty, String> {
    cotoroid_protocol::Difficulty::from_name(text)
        .ok_or_else(|| format!("expected easy, normal or difficult, got `{text}`"))
}

/// The `--party-tactics` word.
fn parse_party_tactics(text: &str) -> Result<cotoroid_protocol::PartyTactics, String> {
    cotoroid_protocol::PartyTactics::from_name(text)
        .ok_or_else(|| format!("expected classic or smart, got `{text}`"))
}

/// The `--enemy-tactics` word (ADR-0056 decision 13).
fn parse_enemy_tactics(text: &str) -> Result<cotoroid_protocol::EnemyTactics, String> {
    cotoroid_protocol::EnemyTactics::from_name(text)
        .ok_or_else(|| format!("expected classic or smart, got `{text}`"))
}

/// A `--party-stance TAG_OR_ID:STANCE` word (ADR-0056 decision 13): the party
/// member (a tag, or an entity index, `#` optional; party members first,
/// then any entity of the module) and its stance.
fn parse_party_stance(
    text: &str,
    world: &cotoroid_core::World,
) -> anyhow::Result<(cotoroid_protocol::EntityId, cotoroid_protocol::PartyStance)> {
    let (who, word) = text
        .rsplit_once(':')
        .with_context(|| format!("--party-stance wants TAG_OR_ID:STANCE, not `{text}`"))?;
    let stance = cotoroid_protocol::PartyStance::from_name(word).with_context(|| {
        format!("expected balanced, aggressive, support or conserve, got `{word}`")
    })?;
    let w = who.trim();
    let digits = w.strip_prefix('#').unwrap_or(w);
    let index = digits.parse::<u32>().ok();
    let member = world
        .control()
        .party()
        .iter()
        .copied()
        .find(|m| match index {
            Some(i) => m.index == i,
            None => world
                .descriptor_of(*m)
                .and_then(|d| d.tag.as_deref())
                .is_some_and(|t| t.eq_ignore_ascii_case(w)),
        });
    let member = match member {
        Some(m) => m,
        None => {
            let view = world
                .module_view()
                .context("the loaded world has no module view")?;
            crate::module_interact::resolve_target(view, w)?
        }
    };
    Ok((member, stance))
}

#[derive(Debug, Args, Clone)]
struct RunArgs {
    #[command(flatten)]
    common: RunCommon,
    /// Number of ticks.
    #[arg(long)]
    ticks: u64,
    /// Write a Cotoroid save (ADR-0031) after tick TICK to PATH, repeatable;
    /// a bare file name goes to the Cotoroid saves directory. At the end each
    /// save prints the hash a run resumed from it must print.
    #[arg(long = "save-at", value_name = "TICK:PATH")]
    save_at: Vec<String>,
    /// The save words of `--save-at after:...` (filled in by the live rewrite).
    #[arg(skip)]
    mark_saves: Vec<String>,
    /// A seam `after:...:NAME`, repeatable (segments, `chain_cmd`): a place in the word sequence
    /// that saves the world as NAME and releases what follows only from the next tick, so that
    /// a run of the later words from that save is the same run.
    #[arg(long = "seam", value_name = "after:...:NAME")]
    seams: Vec<String>,
    /// A word with no command `after:...`, repeatable: what follows it in the sequence waits for
    /// its event (the second end of a conversation, say).
    #[arg(long = "wait", value_name = "after:...")]
    waits: Vec<String>,
    /// End the run at this seam instead of at `--ticks` (which is then the limit).
    #[arg(long = "end-seam", value_name = "NAME")]
    end_seam: Option<String>,
    /// With `--from-cotoroid-save`: words the save's wait state does not hold are new words of
    /// this run, not words whose fate was lost.
    #[arg(long = "segment-resume")]
    segment_resume: bool,
    /// A `--choose` rule that belongs to another segment: never used here is no failure.
    #[arg(long = "rule-elsewhere", value_name = "RULE")]
    rule_elsewhere: Vec<String>,
    /// A mark's digest `NAME=HEX`, repeatable: the mark's save gets a record (`chain_cmd`).
    #[arg(long = "mark-digest", value_name = "NAME=HEX")]
    mark_digests: Vec<String>,
    /// The binary's hash for the records.
    #[arg(long = "mark-build", value_name = "HEX", default_value = "")]
    mark_build: String,
    /// The records say this run started from a stale start.
    #[arg(long = "mark-tainted")]
    mark_tainted: bool,
    /// Fire the marks and write nothing (the world goes the same).
    #[arg(long = "dry-saves")]
    dry_saves: bool,
    /// End the run this many ticks after the first failed live word.
    #[arg(long = "fail-fast", value_name = "N")]
    fail_fast: Option<u64>,
    /// End the run when the word sequence has not moved for this many ticks.
    #[arg(long = "stall", value_name = "N")]
    stall: Option<u64>,
    /// Compute the per-tick snapshot hashes for `chain=` even for marks (doubles the time).
    #[arg(long = "tick-hashes")]
    tick_hashes: bool,
    /// A player move `TICK:x,y[,z]` (millimetres), repeatable. A suffix
    /// `@#N` moves entity N instead of the player (a party member).
    #[arg(long = "move", value_name = "TICK:X,Y[,Z]")]
    moves: Vec<String>,
    /// A player steer `TICK:FACING:GAIT`, repeatable. FACING is the heading
    /// in facing units (0..=65535, 1/65536 turn, counter-clockwise from +Y);
    /// GAIT is stop, walk or run. Command ids are 1, 2, ... in the order
    /// the commands are listed: every `--move` in argument order, then every
    /// `--steer` in argument order; within one tick they reach the core in
    /// that order.
    #[arg(long = "steer", value_name = "TICK:FACING:GAIT")]
    steers: Vec<String>,
    /// Steer the player along the planned path to `X,Y[,Z]` (millimetres)
    /// from core tick TICK, as a player holding a direction key would: the
    /// bot's steering (heading for the next path corner, a `Steer` only when
    /// the heading or gait changes, every fourth leg walking, a `Stop` at the
    /// end). The generated steers follow the other commands in id order and
    /// are printed as `--steer` words. Nothing is sent while a lock blocks
    /// movement or a conversation holds control. Together with
    /// `--dialogue-choose` the steers are decided live beside the replies
    /// (the two schedules merge in tick order) and printed the same way.
    #[arg(long = "steer-follow", value_name = "TICK:X,Y[,Z]")]
    steer_follow: Option<String>,
    /// Answer every reply prompt of a conversation with these 0-based reply
    /// indices, in order (prompt k takes the k-th index when that many
    /// replies are offered, else the first reply; prompts beyond the list
    /// take the first reply). Without this flag (and without `--reply`) no
    /// reply is ever sent. The generated `SelectReply` commands follow the
    /// other commands in id order and are printed as `--reply` words.
    #[arg(
        long = "dialogue-choose",
        value_name = "I,J,...",
        value_delimiter = ',',
        conflicts_with = "replies"
    )]
    dialogue_choose: Option<Vec<u32>>,
    /// A keyed reply `DIALOGUE:NODE:IDX[@VISIT]`, repeatable: at the prompt of node NODE of the
    /// conversation DIALOGUE (its VISIT-th prompt of that node when given) take reply IDX; every
    /// other prompt takes the first reply. The run answers the prompts itself (no positional
    /// list), so a conversation that gains or loses a prompt moves nothing after it.
    /// `DIALOGUE:skip` skips every line of that conversation, as the skip key does.
    #[arg(
        long = "choose",
        value_name = "DIALOGUE:NODE:IDX[@VISIT]",
        conflicts_with_all = ["dialogue_choose", "replies"]
    )]
    choose: Vec<String>,
    /// A reply `TICK:NODE:IDX` for the leader, repeatable (replays what a
    /// `--dialogue-choose` run printed). NODE is the node id of the
    /// conversation's current entry, IDX the 0-based index into its offered
    /// replies. Numbered after every `--move`, `--steer` and followed steer.
    #[arg(
        long = "reply",
        value_name = "TICK:NODE:IDX",
        conflicts_with = "dialogue_choose"
    )]
    replies: Vec<String>,
    /// Print one line per dialogue event (ids and numbers only, never text).
    #[arg(long)]
    dialogue_trace: bool,
    /// An `Interact` of the player with TARGET at core tick TICK,
    /// repeatable (ADR-0020): TARGET is `#N` / `N` (an entity index) or a
    /// tag; `:append` queues behind the player's actions instead of
    /// replacing them; a suffix `@#N` acts as party member N instead of the
    /// player (it must lead, see `--set-leader`; the Godot words carry no
    /// actor). Numbered after every `--move`, `--steer` and
    /// followed steer, before the `--reply` words; printed as headless
    /// Godot `--interact` words.
    #[arg(long = "interact", value_name = "TICK:TARGET[:append]")]
    interacts: Vec<String>,
    /// Print one line per interaction fact (ids and numbers only).
    #[arg(long)]
    interact_trace: bool,
    /// An `Attack` at core tick TICK, repeatable (ADR-0022): ATTACKER and
    /// TARGET are `#N` / `N` (an entity index) or a tag; `:append`
    /// queues behind the attacker's actions. Numbered after the
    /// `--interact` words, before the `--reply` words; the player's are
    /// printed as headless Godot `--attack` words. An entity word that
    /// names nothing in the loaded module (a creature a script makes
    /// during the run, such as `#262`) is looked up at its TICK, in the
    /// world as it is then (this holds for `--interact`, `--attack`,
    /// `--security`, `--bash`, `--use-item`, `--cast`, `--take` and a tag
    /// of `--set-leader`); one that names nothing then is printed as a
    /// `refused:` line, its command is not sent (its id stays used) and
    /// the run continues. Such a command has no Godot word.
    #[arg(long = "attack", value_name = "TICK:ATTACKER:TARGET[:append]")]
    attacks: Vec<String>,
    /// A `SetLeader` at core tick TICK, repeatable (ADR-0027): TARGET is
    /// `#N` / `N` (an entity index; a member that arrives later has its
    /// handle then) or a tag of the loaded module. Numbered after the
    /// `--equip` words, before the `--reply` words; printed as headless
    /// Godot `--set-leader` words.
    #[arg(long = "set-leader", value_name = "TICK:TARGET")]
    set_leaders: Vec<String>,
    /// Answers the party selection screen (`ShowPartySelectionGUI`,
    /// ADR-0027 amendment 1): `auto` sends the automatic policy (the forced
    /// NPCs and nothing else) in the tick after a screen opens; `TICK:SLOTS`
    /// sends one `ChooseParty` at core tick TICK (SLOTS a comma-separated
    /// list of NPC ids, empty for none). Repeatable for `TICK:SLOTS`. The
    /// scripted form is numbered after the `--set-leader` words; either way
    /// the commands are printed as headless Godot `--party-select` words. A
    /// run with `auto` answers conversations like `--dialogue-choose`.
    #[arg(long = "party-select", value_name = "auto|TICK:SLOTS")]
    party_selects: Vec<String>,
    /// Answers the galaxy map (`ShowGalaxyMap`, ADR-0040): `TICK:PLANET` sends
    /// one `ChoosePlanet` for the planet row PLANET at core tick TICK, and
    /// `TICK:cancel` one `CancelGalaxyMap`. Repeatable. Numbered after the
    /// `--party-select` words, before the `--reply` words; printed as headless
    /// Godot `--galaxy-pick` words. The map must be open at that tick (a
    /// script opens it, the Ebon Hawk's console usually); a pick the core
    /// refuses is reported by `--galaxy-trace`.
    #[arg(long = "galaxy-pick", value_name = "TICK:PLANET|TICK:cancel")]
    galaxy_picks: Vec<String>,
    /// Print one line per galaxy-map fact (the map opening and closing, the
    /// picks and their results, the selection script, the module changes that
    /// follow) and the map state and counters at the end (ADR-0040).
    #[arg(long)]
    galaxy_trace: bool,
    /// Print one line per party fact (joins, leaves, leader changes, solo
    /// mode) and the party table and counters at the end (ADR-0027).
    #[arg(long)]
    party_trace: bool,
    /// A `TakeItem` or `TakeAll` of the player at core tick TICK, repeatable
    /// (ADR-0025 amendment 1): CONTAINER is `#N` / `N` (an entity index) or
    /// a tag; ITEM is `#N` / `N` (an item id) or a tag, `all` (the default)
    /// takes everything. The container must be open and in range at that
    /// tick (schedule an `--interact` on it earlier). Numbered after the
    /// `--attack` words, before the `--equip` and `--reply` words; printed
    /// as headless Godot `--take` words.
    #[arg(long = "take", value_name = "TICK:CONTAINER[:ITEM|all]")]
    takes: Vec<String>,
    /// A `PutItem` at core tick TICK, repeatable (v33, ADR-0045): ITEM
    /// (`#N` / `N` or a tag) goes from the party's pack into the open
    /// CONTAINER, and the container's `OnInvDisturbed` runs. `@ACTOR` names
    /// the leader that does it (the player by default). Numbered with the
    /// `--take` words.
    #[arg(long = "put", value_name = "TICK:CONTAINER:ITEM[@ACTOR]")]
    puts: Vec<String>,
    /// A `CloseContainer` at core tick TICK, repeatable (v47, ADR-0045
    /// amendment 1): the CONTAINER closes and its `OnClosed` runs. `@ACTOR`
    /// names the leader that does it (the player by default). Numbered with
    /// the `--take` words.
    #[arg(long = "close-container", value_name = "TICK:CONTAINER[@ACTOR]")]
    close_containers: Vec<String>,
    /// An `Equip` at core tick TICK, repeatable, of the player or (with the
    /// suffix `@ACTOR`, `#N` / `N` or a tag, found at that tick when it joins
    /// during the run) of a party member; each member holds its own pack, so
    /// the item must be in that actor's pack at the tick. ITEM is `#N`
    /// / `N` (an item id) or a tag (found in the module's containers, then
    /// the player's pack, then anywhere, as they are at the load); SLOT is a
    /// slot number or name (`body`, `rightweapon`, ...), by default the
    /// first slot the item's base item allows. Numbered after the `--take`
    /// words, before the `--reply` words; printed as headless Godot
    /// `--equip` words.
    #[arg(long = "equip", value_name = "TICK:ITEM[:SLOT][@ACTOR]")]
    equips: Vec<String>,
    /// An `Unequip` at core tick TICK, repeatable: ITEM is `#N` / `N` or a
    /// tag, worn by the player or by the party member after `@ACTOR` (as
    /// `--equip`). Numbered after the `--equip` words.
    #[arg(long = "unequip", value_name = "TICK:ITEM[@ACTOR]")]
    unequips: Vec<String>,
    /// A `SetStealth` at core tick TICK, repeatable: `on` or `off`, for the
    /// player or the party member after `@ACTOR` (the core refuses an actor
    /// that is not the leader). Numbered after the `--unequip` words.
    #[arg(long = "stealth", value_name = "TICK:on|off[@ACTOR]")]
    stealths: Vec<String>,
    /// The game difficulty: `easy`, `normal` or `difficult`. Sent as
    /// `SetDifficulty` at the run's first tick; without it the world keeps its
    /// difficulty (Normal for a new world, the saved one for a restored save).
    #[arg(long, value_name = "easy|normal|difficult", value_parser = parse_difficulty)]
    difficulty: Option<cotoroid_protocol::Difficulty>,
    /// How the companions make their combat choices (ADR-0056): `classic` or
    /// `smart`. Sent as `SetPartyTactics` at the run's first tick; without it
    /// the world keeps its setting (Classic for a new world, the saved one for
    /// a restored save), so a run without the flag is the run it was before.
    #[arg(long, value_name = "classic|smart", value_parser = parse_party_tactics)]
    party_tactics: Option<cotoroid_protocol::PartyTactics>,
    /// A companion's stance under Smart party tactics (ADR-0056 decision
    /// 13): `TAG_OR_ID:balanced|aggressive|support|conserve`, repeatable. Sent
    /// as `SetPartyStance` at the run's first tick.
    #[arg(long = "party-stance", value_name = "TAG_OR_ID:STANCE")]
    party_stances: Vec<String>,
    /// Whether hostile creatures use the tactician (ADR-0056 decision 13):
    /// `classic` or `smart`. Sent as `SetEnemyTactics` at the run's first
    /// tick; without it the world keeps its setting.
    #[arg(long, value_name = "classic|smart", value_parser = parse_enemy_tactics)]
    enemy_tactics: Option<cotoroid_protocol::EnemyTactics>,
    /// Print the player's pack and equipment at the end of the run, as item
    /// ids, base item ids and counts.
    #[arg(long)]
    inventory: bool,
    /// Print where the party stands at the end of the run: hit points, levels,
    /// credits, the pack by item, the hostile creatures alive; `all` adds the
    /// module's other creatures, doors and placeables.
    #[arg(long = "state-report", value_name = "brief|all", num_args = 0..=1, default_missing_value = "brief")]
    state_report: Option<String>,
    /// A `Buy` of the player at core tick TICK, repeatable (ADR-0037): STORE
    /// is `#N` / `N` (an entity index) or a tag; ITEM is `#N` / `N` (an item
    /// id) or a tag in the store's stock at the load; COUNT defaults to 1.
    /// The store must be open at that tick (a script's `OpenStore`, usually
    /// a conversation's end script). Numbered after the `--equip` words,
    /// before the `--reply` words.
    #[arg(long = "buy", value_name = "TICK:STORE:ITEM[:COUNT]")]
    buys: Vec<String>,
    /// A `Sell` of the player at core tick TICK, repeatable: ITEM is `#N` /
    /// `N` or a tag in the player's pack at the load; with two parts the
    /// store is the module's only store. Numbered with the `--buy` words.
    #[arg(long = "sell", value_name = "TICK:[STORE:]ITEM[:COUNT]")]
    sells: Vec<String>,
    /// A `CloseStore` of the player at core tick TICK, repeatable.
    #[arg(long = "close-store", value_name = "TICK")]
    close_stores: Vec<String>,
    /// A `CloseUpgradeScreen` of the player at core tick TICK, repeatable
    /// (the bench a script's `ShowUpgradeScreen` opens). Numbered after every
    /// other word.
    #[arg(long = "close-upgrade", value_name = "TICK")]
    close_upgrades: Vec<String>,
    /// An `InstallUpgrade` of the leader at core tick TICK, repeatable: the
    /// pack upgrade `item=NAME` goes into the first empty slot that fits it,
    /// worn items first (live words only; the bench must be open).
    #[arg(long = "install-upgrade", value_name = "TICK:item=UPGRADE")]
    install_upgrades: Vec<String>,
    /// A `RemoveUpgrade` of the leader at core tick TICK, repeatable: the
    /// installed upgrade whose tag is `item=NAME` goes back to the leader's
    /// pack, worn items first (live words only; the bench must be open).
    #[arg(long = "remove-upgrade", value_name = "TICK:item=UPGRADE")]
    remove_upgrades: Vec<String>,
    /// A `SkipNode` of the player at core tick TICK for dialogue node NODE,
    /// repeatable (the player cutting a line short, as the Godot frontend's
    /// skip key does). Numbered after every other word.
    #[arg(long = "skip-node", value_name = "TICK:NODE")]
    skip_nodes: Vec<String>,
    /// Print one line per store fact (opens with their stock and prices,
    /// closes, purchases, sales, credit changes, trade command results).
    #[arg(long)]
    store_trace: bool,
    /// Print one line per item fact (item commands and their results,
    /// containers opened with their contents, moves, equips, item hooks).
    #[arg(long)]
    item_trace: bool,
    /// Print the creatures with their factions and hostility, one line per
    /// combat fact (rolls, modifiers, defences, damage, deaths, hooks) and
    /// the combat counters, as numbers.
    #[arg(long)]
    combat_trace: bool,
    /// Print one line per Force power fact (casts started, taking effect and
    /// failed, the effects their impact scripts applied) and the power
    /// counters (ADR-0028), as numbers. The counters also print with
    /// `--combat-trace`.
    #[arg(long)]
    power_trace: bool,
    /// Print the effects applied per kind, removed per reason and not
    /// applied, the saving throws, the experience given, the feats and skill
    /// ranks, and the derived view of the player (ADR-0026), as numbers.
    #[arg(long)]
    effects_report: bool,
    /// Print the faction and perception report after the run: events per
    /// creature, the `GetIsEnemy` counts per faction, counters (ADR-0024).
    #[arg(long)]
    perception_report: bool,
    /// Print one line per perception event (tick, observer, kind, other).
    #[arg(long)]
    perception_trace: bool,
    /// Print the blocking footprints of the area's doors and placeables and
    /// the creature body radii (ADR-0015 amendment 4), as numbers.
    #[arg(long)]
    blocking_report: bool,
    /// Print one line per module change or refused transition (module and
    /// waypoint names, ids and numbers only), then the transition counters
    /// (ADR-0023). The counters print whenever a transition was requested.
    #[arg(long)]
    transition_trace: bool,
    /// Print one line per presentation event (fades, area flags, camera,
    /// music, sound, movies) and scripted attack: ticks, ids and numbers
    /// (ADR-0029). The counters print whenever a script made any.
    #[arg(long)]
    presentation_trace: bool,
    /// Print one line per started animation (tick, entity, clip, length,
    /// loop or once, speed), as numbers and clip names, then their count.
    #[arg(long)]
    anim_trace: bool,
    /// **Test-only.** Request a transition to MODULE (arriving at WAYPOINT, or
    /// at the entry point without one) just before tick TICK's step, as a
    /// script's `StartNewModule` would; repeatable. For runs where the
    /// content offers no transition that can be reached without combat; the
    /// request takes the real path from there.
    #[arg(
        long = "force-transition",
        value_name = "TICK:MODULE[:WAYPOINT]",
        conflicts_with = "steer_follow"
    )]
    force_transition: Vec<String>,
    /// **Test-only.** Also load SCRIPT (and the scripts it hands off to, and
    /// the templates it creates objects from) as if a hook of the module
    /// named it; repeatable. For runs of content scripts that the chain of
    /// events would reach later.
    #[arg(long = "load-script", value_name = "SCRIPT")]
    load_scripts: Vec<String>,
    /// **Test-only.** Run the loaded script NAME at the start of tick TICK
    /// with TARGET (`#N` or a tag; the player by default) as `OBJECT_SELF`;
    /// repeatable. The script must be loaded (a hook names it, or
    /// `--load-script`); one named by `--load-script` that only a later
    /// module supplies is queued and runs if it is loaded when due.
    #[arg(long = "run-script", value_name = "TICK:SCRIPT[:TARGET]")]
    run_scripts: Vec<String>,
    /// **Test-only.** Give the party AMOUNT credits at the start of tick
    /// TICK, as a script's `GiveGoldToCreature` would; repeatable. For runs
    /// whose scripted player has not earned what the content asks for.
    #[arg(long = "force-credits", value_name = "TICK:AMOUNT")]
    force_credits: Vec<String>,
    /// Stand in for the minigames the game has and Cotoroid has not built
    /// (the swoop race, the turret game): `win` or `lose` ends a minigame
    /// module at once through the content's own scripts (ADR-0041); `off`
    /// (the default) leaves it as it is. A host option: not in the hash.
    #[arg(
        long = "minigame",
        value_name = "off|win|lose|play",
        default_value = "off"
    )]
    minigame: String,
    /// (ADR-0059) What the saves of this run carry in their debug section:
    /// `standard` (the small set every save carries) or `full` (every
    /// counter, of the current module and every kept one). A host option.
    #[arg(
        long = "debug-capture",
        value_name = "standard|full",
        default_value = "standard"
    )]
    debug_capture: String,
    /// (ADR-0059) Keep the last 256 commands and save them, so a report can
    /// be replayed from shortly before the save. Off by default.
    #[arg(long = "debug-commands")]
    debug_commands: bool,
    /// (ADR-0059) Switch on an investigation's own debug entries by name
    /// (repeatable); they are saved as `investigation.<name>`.
    #[arg(long = "debug-record", value_name = "NAME")]
    debug_record: Vec<String>,
    /// With `--minigame=play`: a headless policy plays the real race or turret
    /// game (`hold`, `seek`, `aim`; ADR-0049). The commands it sent are
    /// printed as words that replay the run.
    #[arg(long = "minigame-policy", value_name = "hold|seek|aim|weave")]
    minigame_policy: Option<String>,
    /// With `--minigame=play`: the held input from tick TICK on, steering
    /// -1000..1000, fire 0 or 1 and, if given, jump 0 or 1; repeatable.
    #[arg(long = "mg-input", value_name = "TICK:STEER:FIRE[:JUMP]")]
    mg_inputs: Vec<String>,
    /// With `--minigame=play`: an aim delta at tick TICK in thousandths of a
    /// degree; repeatable.
    #[arg(long = "mg-aim", value_name = "TICK:X:Z")]
    mg_aims: Vec<String>,
    /// Also print the version-neutral determinism hash (the same hash with
    /// the protocol version set to 0, ADR-0049) after the ordinary one, so a
    /// run can be compared across a protocol bump.
    #[arg(long = "hash-neutral")]
    hash_neutral: bool,
    /// Plays the Pazaak matches the content asks for (`PlayPazaak`, ADR-0043)
    /// with the core's simple policy: `play`, or `off` (the default: the match
    /// opens and waits). Not in the hash of a run that meets no match.
    #[arg(long = "pazaak", value_name = "off|play", default_value = "off")]
    pazaak: String,
    /// Print which loaded scripts call ROUTINE, with their call-site counts
    /// (before the run); repeatable.
    #[arg(long = "call-sites", value_name = "ROUTINE")]
    call_sites: Vec<String>,
    #[command(flatten)]
    scripts: ScriptFlags,
    #[command(flatten)]
    level: crate::module_levelup::LevelUpFlags,
    #[command(flatten)]
    actions: crate::module_actions::ActionFlags,
    #[command(flatten)]
    pc: crate::module_sheet::PcFlags,
    /// Print one line per script run, drop, destruction and trigger crossing.
    #[arg(long)]
    trace_scripts: bool,
    /// How many fallback routines the summary lists.
    #[arg(long, default_value_t = 20)]
    top: usize,
    /// Write every event of the run, one compact line each (tick, type, JSON of
    /// ids and numbers; no text), to FILE for `cotoroid-cli divergence`.
    #[arg(long = "events-out", value_name = "FILE")]
    events_out: Option<PathBuf>,
    /// This run is deliberately short: live words still waiting at its end and
    /// `--choose` rules that answered nothing do not fail it (they are still
    /// counted). A word rejected or superseded by the core, a live word that
    /// failed and a refused deferred word always fail the run (exit code 1,
    /// after the hash lines, the saves and the events).
    #[arg(long = "partial")]
    partial: bool,
    /// Write, for every scripted word, the stable names (tags, templates, item
    /// resrefs with ranks) of the entities and items it names at the tick it is
    /// sent, to FILE, for converting words.
    #[arg(long = "name-report", value_name = "FILE")]
    name_report: Option<PathBuf>,
    /// A trial run: entity words that name nothing at the load and whose tick
    /// is at or before the save the run resumes from, or after `--ticks`, are
    /// dropped instead of being looked up (the lookup runs the simulation to
    /// their tick, which costs most of a short trial run from a save). The
    /// words are never sent in this run, so its events and hash are the same;
    /// not allowed with `--save-at` (a save would keep fewer future words).
    #[arg(long)]
    trial: bool,
}

/// Script settings shared by `module run` and `module scripts` (ADR-0012).
#[derive(Debug, Args, Clone, Copy)]
struct ScriptFlags {
    /// Abort a script that calls an unimplemented routine (default: return
    /// the type's default and count it).
    #[arg(long)]
    strict: bool,
    /// Load the module without running any script.
    #[arg(long, conflicts_with = "strict")]
    no_scripts: bool,
}

impl ScriptFlags {
    fn options(self) -> LoadOptions {
        let mode = if self.no_scripts {
            ScriptMode::Off
        } else if self.strict {
            ScriptMode::Strict
        } else {
            ScriptMode::Fallback
        };
        LoadOptions {
            scripts: ScriptConfig {
                mode,
                ..ScriptConfig::default()
            },
        }
    }
}

#[derive(Debug, Args)]
struct ScriptsArgs {
    #[command(flatten)]
    common: Common,
}

/// Parses `x,y` or `x,y,z` (integers, millimetres); `z` defaults to
/// `default_z`.
///
/// # Errors
///
/// Text that is not two or three integers.
pub fn parse_point(text: &str, default_z: i64) -> anyhow::Result<Position> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let num = |s: &str| {
        s.parse::<i64>()
            .with_context(|| format!("`{s}` is not an integer (millimetres)"))
    };
    match parts.as_slice() {
        [x, y] => Ok(Position::new(num(x)?, num(y)?, default_z)),
        [x, y, z] => Ok(Position::new(num(x)?, num(y)?, num(z)?)),
        _ => bail!("expected x,y or x,y,z in millimetres, got `{text}`"),
    }
}

/// Parses a `TICK:x,y[,z]` move for the player.
///
/// # Errors
///
/// Malformed text.
pub fn parse_move(
    text: &str,
    player: cotoroid_protocol::EntityId,
    default_z: i64,
) -> anyhow::Result<ScheduledCommand> {
    let (text, acting) = crate::module_party::split_actor(text)?;
    let player = acting.unwrap_or(player);
    let (tick, point) = text
        .split_once(':')
        .with_context(|| format!("expected TICK:x,y[,z], got `{text}`"))?;
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    Ok(ScheduledCommand {
        tick,
        // Numbered by `number_commands` once the whole script is known.
        id: CommandId(0),
        command: CoreCommand::MoveIntent {
            entity: player,
            target: parse_point(point, default_z)?,
        },
    })
}

/// A module opened from the active profile.
struct Opened {
    manager: ResourceManager,
    profile: String,
    /// The content profile (its talk table is read through it).
    content: ContentProfile,
}

fn open(config_args: &ConfigArgs, module: &str) -> anyhow::Result<Opened> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _report) =
        ResourceManager::open_profile(&profile, stack_options(None, false)?)
            .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let name = ResRef::new(module).with_context(|| format!("`{module}` is not a module name"))?;
    manager
        .set_module_by_name(Some(&name))
        .with_context(|| format!("cannot load module `{module}`"))?;
    Ok(Opened {
        manager,
        profile: profile.id.to_string(),
        content: profile,
    })
}

fn load(config_args: &ConfigArgs, common: &Common) -> anyhow::Result<(LoadedModule, String)> {
    load_with(config_args, common, &LoadOptions::default())
}

fn load_with(
    config_args: &ConfigArgs,
    common: &Common,
    options: &LoadOptions,
) -> anyhow::Result<(LoadedModule, String)> {
    let (loaded, profile, _) = load_full(config_args, common, options, &PlayerSpec::default())?;
    Ok((loaded, profile))
}

fn load_full(
    config_args: &ConfigArgs,
    common: &Common,
    options: &LoadOptions,
    player: &PlayerSpec,
) -> anyhow::Result<(LoadedModule, String, ContentProfile)> {
    load_full_extra(config_args, common, options, player, &[])
}

/// [`load_full`] that also loads the scripts in `extra` (`--load-script`).
fn load_full_extra(
    config_args: &ConfigArgs,
    common: &Common,
    options: &LoadOptions,
    player: &PlayerSpec,
    extra: &[String],
) -> anyhow::Result<(LoadedModule, String, ContentProfile)> {
    let opened = open(config_args, &common.module)?;
    let mut loaded = cotoroid_core::load_module_with_scripts(
        &opened.manager,
        &common.module,
        common.seed,
        options,
        player,
        extra,
    )
    .with_context(|| format!("cannot load module `{}` into the core", common.module))?;
    // The world can enter other modules through the same profile
    // (ADR-0023).
    loaded
        .world
        .attach_module_source(Arc::new(ManagerModuleSource::new(opened.manager, *options)));
    Ok((loaded, opened.profile, opened.content))
}

/// Loads `module` with scripts on from the active profile, and hands back
/// the module source over the same profile (for `content transitions`).
///
/// # Errors
///
/// Configuration, resource or load errors.
pub fn load_with_source(
    config_args: &ConfigArgs,
    module: &str,
    seed: u64,
) -> anyhow::Result<(LoadedModule, String, Arc<dyn cotoroid_core::ModuleSource>)> {
    let opened = open(config_args, module)?;
    let options = LoadOptions::default();
    let loaded = load_module_with_player(
        &opened.manager,
        module,
        seed,
        &options,
        &PlayerSpec::default(),
    )
    .with_context(|| format!("cannot load module `{module}` into the core"))?;
    let source: Arc<dyn cotoroid_core::ModuleSource> =
        Arc::new(ManagerModuleSource::new(opened.manager, options));
    Ok((loaded, opened.profile, source))
}

/// Loads `module` with scripts on from the active profile (for other
/// commands: `content dialogue`).
///
/// # Errors
///
/// Configuration, resource or load errors.
pub fn load_named(
    config_args: &ConfigArgs,
    module: &str,
    seed: u64,
) -> anyhow::Result<(LoadedModule, String)> {
    let common = Common {
        module: module.to_owned(),
        seed,
    };
    load_with(config_args, &common, &LoadOptions::default())
}

/// Attaches the profile's `dialog.tlk` (read through its accessor, which
/// sees the `k1-modded` overlay) to `world` when there is one (the
/// Godot adapter does the same, so the hashes stay equal: line timing
/// without voice-over reads talk-table text lengths). Returns a one-line
/// note: the talk table's size and digest prefix, or why none was attached.
///
/// # Errors
///
/// The file exists but cannot be read or is not a talk table.
pub fn attach_talk_table(world: &mut World, profile: &ContentProfile) -> anyhow::Result<String> {
    let Some(bytes) = profile
        .talk_table_bytes()
        .with_context(|| format!("cannot read the {} talk table", profile.id))?
    else {
        return Ok("talk table: none (dialog.tlk not found in the install root)".to_owned());
    };
    let table = TalkTable::parse(bytes)
        .with_context(|| format!("the {} dialog.tlk is not a talk table", profile.id))?;
    let note = format!(
        "talk table: {} strings, sha256 {}...",
        table.len(),
        &table.digest()[..16.min(table.digest().len())]
    );
    world.attach_talk_table(Arc::new(table));
    Ok(note)
}

fn mm(p: Position) -> String {
    format!("({}, {}, {})", p.x_mm, p.y_mm, p.z_mm)
}

/// Renders the `module load` summary.
#[must_use]
pub fn render_load(loaded: &LoadedModule, profile: &str, trace: bool) -> String {
    let r = &loaded.report;
    let w = &r.walkmesh;
    let mut out = String::new();
    let _ = writeln!(out, "module: {}", r.module);
    let _ = writeln!(out, "profile: {profile}");
    let _ = writeln!(
        out,
        "area: {} (areas in module: {})",
        r.area, r.areas_in_module
    );
    // The area's camera style row (ADR-0039 amendment 3), as a number only.
    let camera_style = loaded
        .world
        .module_view()
        .and_then(|v| v.lighting.camera_style.as_ref())
        .map_or_else(
            || "none".to_owned(),
            |s| {
                format!(
                    "row {} (distance {} mm, height {} mm, pitch {} mdeg, view angle {} mdeg)",
                    s.row, s.distance_mm, s.height_mm, s.pitch_millideg, s.view_angle_millideg
                )
            },
        );
    let _ = writeln!(out, "camera_style: {camera_style}");
    let _ = writeln!(
        out,
        "rooms: {} (placeholder {}, without walkmesh {}, empty walkmesh {})",
        r.rooms, r.rooms_placeholder, r.rooms_without_walkmesh, r.rooms_empty_walkmesh
    );
    let git: Vec<String> = r
        .git_counts
        .iter()
        .map(|(k, n)| format!("{k}={n}"))
        .collect();
    let total: usize = r.git_counts.iter().map(|(_, n)| n).sum();
    let _ = writeln!(out, "git objects: {total} ({})", git.join(" "));
    let unresolved: Vec<String> = r
        .unresolved_model
        .iter()
        .map(|(k, n)| format!("{k}={n}"))
        .collect();
    let _ = writeln!(
        out,
        "entities: {} (with model {}, no model by kind {}, unresolved model: {})",
        r.entities,
        r.with_model,
        r.no_model_by_kind,
        unresolved.join(" ")
    );
    let h = &r.heads;
    let _ = writeln!(
        out,
        "creature heads: attached {} (backuphead {}); none by type {}, no head row {}, unusable heads.2da row {}, model missing {}",
        h.attached, h.via_backup, h.no_head_by_type, h.no_head_row, h.row_unusable, h.model_missing
    );
    let _ = writeln!(
        out,
        "templates: missing {}, unreadable {}; facings defaulted {}",
        r.templates_missing, r.templates_unreadable, r.facing_defaulted
    );
    if !r.template_names_invalid.is_empty() {
        let _ = writeln!(
            out,
            "templates named by no valid resref (over 16 bytes, treated as missing): {}",
            r.template_names_invalid.join(" ")
        );
    }
    let _ = writeln!(
        out,
        "placed creatures stood on the floor: {} (largest height change {} mm)",
        r.creatures_grounded, r.creatures_grounded_max_mm
    );
    let _ = writeln!(
        out,
        "walkmesh faces: {} (walkable {}, non-walkable {}, degenerate {}, vertical {}, unknown material {}, bad vertex index {})",
        w.faces,
        w.walkable,
        w.non_walkable,
        w.degenerate,
        w.vertical,
        w.unknown_material,
        w.bad_vertex_index
    );
    let _ = writeln!(
        out,
        "adjacency: exact {}, snapped {} (tolerance {} mm), non-manifold {}, boundary edges {}",
        w.edges_exact,
        w.edges_snapped,
        cotoroid_core::walkmesh::SNAP_MM,
        w.non_manifold_edges,
        w.boundary_edges
    );
    let other_unmatched = w
        .transition_edges_unmatched
        .saturating_sub(w.transition_unmatched_unpathable + w.transition_unmatched_no_target);
    let _ = writeln!(
        out,
        "transition edges: {} (unmatched {}); linked within {} mm {}, by overlap {}; unmatched by cause: on an unwalkable face {}, target room without walkable faces {}, other {}",
        w.transition_edges,
        w.transition_edges_unmatched,
        cotoroid_core::walkmesh::TRANSITION_SNAP_MM,
        w.transition_edges_wide,
        w.transition_edges_partial,
        w.transition_unmatched_unpathable,
        w.transition_unmatched_no_target,
        other_unmatched
    );
    let _ = writeln!(
        out,
        "coordinates: nan {}, saturated {}; grid cell {} mm, cells {}, max faces per cell {}",
        w.nan_coordinates,
        w.saturated_coordinates,
        w.grid_cell_mm,
        w.grid_cells,
        w.max_faces_per_cell
    );
    match r.entry_face {
        Some(face) => {
            let _ = writeln!(out, "entry: {} mm on walkable face {face}", mm(r.entry));
        }
        None => {
            let _ = writeln!(out, "entry: {} mm, NOT on a walkable face", mm(r.entry));
        }
    }
    let _ = writeln!(
        out,
        "thin polygons: {} (trigger and encounter polygons narrower than {} mm, twice the run step; degenerate, width 0: {}){}",
        r.thin_polygons,
        cotoroid_core::module::THIN_POLYGON_WIDTH_MM,
        r.degenerate_polygons,
        if r.thin_polygon_widths_mm.is_empty() {
            String::new()
        } else {
            format!("; widths {:?} mm", r.thin_polygon_widths_mm)
        }
    );
    let mut layers: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for read in &r.reads {
        let key = read
            .layer
            .map_or_else(|| "missing".to_owned(), |l| format!("layer {l}"));
        *layers.entry(key).or_default() += 1;
    }
    let layers: Vec<String> = layers.iter().map(|(k, n)| format!("{k}: {n}")).collect();
    let _ = writeln!(out, "reads: {} ({})", r.reads.len(), layers.join(", "));
    out.push_str(&crate::module_sheet::render_sheets(loaded));
    out.push_str(&crate::module_items::render_items(loaded));
    out.push_str(&crate::module_stores::render_load(loaded));
    out.push_str(&crate::module_scripts::render_script_load(&r.scripts));
    for note in &r.notes {
        let _ = writeln!(out, "note: {note}");
    }
    if trace {
        for read in &r.reads {
            match (&read.provider, read.layer, read.size, &read.sha256) {
                (Some(p), Some(l), Some(size), Some(sha)) => {
                    let shadowed = if read.shadowed.is_empty() {
                        String::new()
                    } else {
                        format!(" shadows [{}]", read.shadowed.join(", "))
                    };
                    let _ = writeln!(
                        out,
                        "trace: {} <- {p} (layer {l}) {size} bytes sha256 {}{shadowed}",
                        read.key,
                        &sha[..16.min(sha.len())]
                    );
                }
                _ => {
                    let _ = writeln!(out, "trace: {} <- not found", read.key);
                }
            }
        }
    }
    out
}

/// Renders a planned path (or why there is none).
#[must_use]
pub fn render_path(loaded: &LoadedModule, from: Position, to: Position) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "from: {} mm", mm(from));
    let _ = writeln!(out, "to: {} mm", mm(to));
    match loaded.world.plan_path(from, to) {
        None => {
            let _ = writeln!(out, "path: no walkmesh");
        }
        Some(Err(e)) => {
            let _ = writeln!(out, "path: none ({e:?})");
        }
        Some(Ok(path)) => {
            let _ = writeln!(
                out,
                "path: length {} mm, corridor faces {}, corners {}",
                path.length_mm,
                path.corridor.len(),
                path.corners.len()
            );
            for c in &path.corners {
                let _ = writeln!(out, "corner: ({}, {}, {}) mm", c[0], c[1], c[2]);
            }
        }
    }
    out
}

/// Walkable face centroids reachable from the entry point, farthest by path
/// length first.
#[must_use]
pub fn far_points(loaded: &LoadedModule, count: usize) -> Vec<(Position, u64)> {
    let Some(mesh) = loaded.world.walkmesh() else {
        return Vec::new();
    };
    let entry = loaded.report.entry;
    let view = mesh.view();
    let mut found: Vec<(u64, Position)> = Vec::new();
    for (i, face) in view.faces.iter().enumerate() {
        if face.class != FaceClass::Walkable {
            continue;
        }
        let pts = face.vertices.map(|v| view.vertices[v as usize]);
        let c = Position::new(
            (pts[0].x_mm + pts[1].x_mm + pts[2].x_mm) / 3,
            (pts[0].y_mm + pts[1].y_mm + pts[2].y_mm) / 3,
            (pts[0].z_mm + pts[1].z_mm + pts[2].z_mm) / 3,
        );
        let Ok(face_id) = u32::try_from(i) else {
            continue;
        };
        if mesh.locate_walkable([c.x_mm as i32, c.y_mm as i32, c.z_mm as i32]) != Some(face_id) {
            continue;
        }
        if let Some(Ok(path)) = loaded.world.plan_path(entry, c) {
            found.push((path.length_mm, c));
        }
    }
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| (a.1.x_mm, a.1.y_mm).cmp(&(b.1.x_mm, b.1.y_mm)))
    });
    // Spread the picks: skip points within 20 m of one already chosen.
    let mut picked: Vec<(Position, u64)> = Vec::new();
    for (len, p) in found {
        if picked.len() >= count {
            break;
        }
        let close = picked.iter().any(|(q, _)| {
            let (dx, dy) = (p.x_mm - q.x_mm, p.y_mm - q.y_mm);
            dx * dx + dy * dy < 20_000 * 20_000
        });
        if !close {
            picked.push((p, len));
        }
    }
    picked
}

/// Runs `module`.
///
/// # Errors
///
/// Configuration, resource or load errors; malformed coordinates.
/// A copy of the run arguments in which every live word (a wait, or a name)
/// has a placeholder tick, see `live_words`.
fn live_rewrite(a: &RunArgs, rw: &mut crate::live_words::Rewriter) -> anyhow::Result<Box<RunArgs>> {
    let mut b = Box::new(a.clone());
    let (marks, plain): (Vec<String>, Vec<String>) = std::mem::take(&mut b.save_at)
        .into_iter()
        .partition(|w| w.trim().starts_with("after:"));
    b.save_at = plain;
    b.mark_saves = marks;
    for list in [
        &mut b.moves,
        &mut b.steers,
        &mut b.interacts,
        &mut b.attacks,
        &mut b.set_leaders,
        &mut b.party_selects,
        &mut b.galaxy_picks,
        &mut b.takes,
        &mut b.puts,
        &mut b.close_containers,
        &mut b.equips,
        &mut b.unequips,
        &mut b.stealths,
        &mut b.buys,
        &mut b.sells,
        &mut b.close_stores,
        &mut b.close_upgrades,
        &mut b.install_upgrades,
        &mut b.remove_upgrades,
        &mut b.skip_nodes,
        &mut b.actions.use_items,
        &mut b.actions.throw_at,
        &mut b.actions.security,
        &mut b.actions.bash,
        &mut b.actions.casts,
        &mut b.actions.mode_attacks,
        &mut b.actions.use_skills,
        &mut b.actions.attach_mines,
        &mut b.level.level_up,
        // Marks last: the other words keep their places in the engine, with or without them.
        &mut b.waits,
        &mut b.seams,
        &mut b.mark_saves,
    ] {
        *list = rw.all(list)?;
    }
    Ok(b)
}

pub fn run(args: &ModuleArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let mut exit = ExitCode::SUCCESS;
    match &args.kind {
        ModuleKind::Load(a) => {
            let spec = a.pc.spec()?;
            let (loaded, profile, _) =
                load_full(config_args, &a.common, &LoadOptions::default(), &spec)?;
            print!("{}", crate::module_sheet::render_header(&spec));
            print!("{}", crate::module_sheet::render_header_notes(&loaded));
            print!("{}", render_load(&loaded, &profile, a.trace));
            print!("{}", crate::module_perception::render_load(&loaded.report));
            print!("{}", crate::module_blocking::render_load(&loaded.report));
            print!("{}", crate::module_actions::render_load(&loaded.report));
        }
        ModuleKind::Path(a) => {
            let (loaded, _) = load(config_args, &a.common)?;
            let from = match &a.from {
                Some(text) => parse_point(text, loaded.report.entry.z_mm)?,
                None => loaded.report.entry,
            };
            let to = parse_point(&a.to, from.z_mm)?;
            print!("{}", render_path(&loaded, from, to));
        }
        ModuleKind::Far(a) => {
            let (loaded, _) = load(config_args, &a.common)?;
            println!("entry: {} mm", mm(loaded.report.entry));
            for (p, len) in far_points(&loaded, a.count) {
                println!("far: {} mm, path length {len} mm", mm(p));
            }
        }
        ModuleKind::Scripts(a) => {
            let (loaded, _) = load(config_args, &a.common)?;
            print!("{}", crate::module_scripts::render_hooks(&loaded));
        }
        ModuleKind::Run(a) => {
            let mut rewriter = crate::live_words::Rewriter::default();
            let rewritten = live_rewrite(a, &mut rewriter)?;
            let a = &rewritten;
            let spec = a.pc.spec()?;
            // Cotoroid saves (ADR-0031): the world restored from one, and
            // the start line a save made by this run records.
            let mut resumed_path: Option<PathBuf> = None;
            let mut resumed: Option<(
                cotoroid_save::native::NativeHeader,
                Option<cotoroid_core::world_save::DriverState>,
            )> = None;
            let origin;
            let (mut loaded, profile, content) = match (
                &a.common.from_save,
                &a.common.from_cotoroid_save,
            ) {
                (_, Some(path)) => {
                    if spec != PlayerSpec::default() {
                        bail!(
                            "--pc-* cannot be combined with --from-cotoroid-save: the save holds the player"
                        );
                    }
                    let r = crate::cotoroid_saves::restore_for_run(
                        config_args,
                        path,
                        &a.scripts.options(),
                        if a.common.bring_forward {
                            cotoroid_core::world_save::RestoreMode::BringForward
                        } else {
                            cotoroid_core::world_save::RestoreMode::Exact
                        },
                    )?;
                    origin = r.header.origin.clone();
                    resumed_path = Some(r.save_path.clone());
                    resumed = Some((r.header, r.driver));
                    (r.loaded, r.profile, r.content)
                }
                (Some(save), None) => {
                    origin = cotoroid_core::world_save::RunOrigin::tool("original save");
                    crate::saves_load::start_for_run(
                        config_args,
                        save,
                        &spec,
                        a.common.seed,
                        &a.scripts.options(),
                    )?
                }
                (None, None) => {
                    let full = load_full_extra(
                        config_args,
                        &a.common.common(),
                        &a.scripts.options(),
                        &spec,
                        &a.load_scripts,
                    )?;
                    println!("{}", cotoroid_core::RunStart::Content.header_line());
                    print!("{}", crate::module_sheet::render_header(&spec));
                    print!("{}", crate::module_sheet::render_header_notes(&full.0));
                    origin = cotoroid_core::world_save::RunOrigin::content(Some(&spec.header()));
                    full
                }
            };
            print!("{}", crate::module_sheet::render_sheets(&loaded));
            let talk_note = attach_talk_table(&mut loaded.world, &content)?;
            println!("{talk_note}");
            let stand_in = cotoroid_core::minigame::MinigameStandIn::from_word(&a.minigame)
                .with_context(|| {
                    format!(
                        "--minigame wants off, win, lose or play, not `{}`",
                        a.minigame
                    )
                })?;
            loaded.world.set_minigame_stand_in(stand_in);
            loaded
                .world
                .set_debug_options(cotoroid_core::debug::DebugOptions {
                    capture: match a.debug_capture.as_str() {
                        "standard" => cotoroid_core::debug::DebugCapture::Standard,
                        "full" => cotoroid_core::debug::DebugCapture::Full,
                        other => {
                            anyhow::bail!("--debug-capture wants standard or full, not `{other}`")
                        }
                    },
                    recent_commands: a.debug_commands,
                    records: a.debug_record.iter().cloned().collect(),
                });
            let player = loaded
                .world
                .player()
                .context("the loaded world has no player")?;
            let entry_z = loaded.report.entry.z_mm;
            if !a.call_sites.is_empty() {
                print!(
                    "{}",
                    crate::module_objects::render_call_sites(&loaded.world, &a.call_sites)
                );
            }
            let forced_scripts = a
                .run_scripts
                .iter()
                .map(|w| crate::module_objects::parse_run_script(w, &loaded.world))
                .collect::<anyhow::Result<Vec<_>>>()?;
            crate::module_objects::install_run_scripts(
                &mut loaded.world,
                &forced_scripts,
                &a.load_scripts,
            )?;
            for word in &a.force_credits {
                let (tick, amount) = word
                    .split_once(':')
                    .with_context(|| format!("--force-credits wants TICK:AMOUNT, not `{word}`"))?;
                loaded.world.force_credits(
                    tick.trim()
                        .parse()
                        .with_context(|| format!("`{tick}` is not a tick"))?,
                    amount
                        .trim()
                        .parse()
                        .with_context(|| format!("`{amount}` is not an amount"))?,
                );
            }
            let mut script = a
                .moves
                .iter()
                .map(|m| parse_move(m, player, entry_z))
                .collect::<anyhow::Result<Vec<_>>>()?;
            if let Some(difficulty) = a.difficulty {
                // The run's first tick: a restored save starts far past tick 1.
                script.push(ScheduledCommand {
                    tick: loaded.world.tick().0 + 1,
                    id: CommandId(0),
                    command: cotoroid_protocol::CoreCommand::SetDifficulty { difficulty },
                });
            }
            if let Some(tactics) = a.party_tactics {
                // (ADR-0056) Likewise at the run's first tick.
                script.push(ScheduledCommand {
                    tick: loaded.world.tick().0 + 1,
                    id: CommandId(0),
                    command: cotoroid_protocol::CoreCommand::SetPartyTactics { tactics },
                });
            }
            if let Some(tactics) = a.enemy_tactics {
                // (ADR-0056 decision 13) Likewise.
                script.push(ScheduledCommand {
                    tick: loaded.world.tick().0 + 1,
                    id: CommandId(0),
                    command: cotoroid_protocol::CoreCommand::SetEnemyTactics { tactics },
                });
            }
            for word in &a.party_stances {
                let (member, stance) = parse_party_stance(word, &loaded.world)?;
                script.push(ScheduledCommand {
                    tick: loaded.world.tick().0 + 1,
                    id: CommandId(0),
                    command: cotoroid_protocol::CoreCommand::SetPartyStance { member, stance },
                });
            }
            for s in &a.steers {
                script.push(crate::module_control::parse_steer(s, player)?);
            }
            // With `--dialogue-choose` the steers are decided live beside the
            // replies (below), not in a private run without them.
            let combined = a.steer_follow.is_some() && a.dialogue_choose.is_some();
            if let (Some(text), false) = (&a.steer_follow, combined) {
                let follow = crate::module_control::parse_follow(text, entry_z)?;
                let steers = crate::module_control::follow_with_steers(
                    &loaded.world,
                    &script,
                    follow,
                    a.ticks,
                )?;
                println!(
                    "follow steers ({}): {}",
                    steers.len(),
                    crate::module_control::steer_words(&steers)
                );
                script.extend(steers);
            }
            let mut pending = crate::module_deferred::Pending::default();
            if !a.interacts.is_empty() {
                let view = loaded
                    .world
                    .module_view()
                    .context("the loaded world has no module view")?;
                for i in &a.interacts {
                    script.push(crate::module_interact::parse_interact(
                        i,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                println!(
                    "interact words: {}",
                    crate::module_interact::interact_words(&script, view)
                );
            }
            if !a.attacks.is_empty() || a.combat_trace {
                let view = loaded
                    .world
                    .module_view()
                    .context("the loaded world has no module view")?;
                for t in &a.attacks {
                    script.push(crate::module_combat::parse_attack(t, view, &mut pending)?);
                }
                println!(
                    "attack words: {}",
                    crate::module_combat::attack_words(&script, view)
                );
                print!("{}", crate::module_combat::render_creatures(&loaded.world));
            }
            if a.actions.any() {
                let view = loaded
                    .world
                    .module_view()
                    .cloned()
                    .context("the loaded world has no module view")?;
                a.actions.apply_locks(&mut loaded.world, &view)?;
                a.actions.apply_gives(&mut loaded.world, player)?;
                print!("{}", crate::module_actions::render_load(&loaded.report));
                script.extend(
                    a.actions
                        .schedule(&loaded.world, &view, player, &mut pending)?,
                );
                println!(
                    "action words: {}",
                    crate::module_actions::words(&script, &view)
                );
            }
            if !a.takes.is_empty()
                || !a.puts.is_empty()
                || !a.close_containers.is_empty()
                || !a.equips.is_empty()
                || !a.unequips.is_empty()
                || !a.stealths.is_empty()
            {
                let view = loaded
                    .world
                    .module_view()
                    .context("the loaded world has no module view")?;
                for t in &a.takes {
                    script.push(crate::module_inventory::parse_take(
                        t,
                        &loaded.world,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.puts {
                    script.push(crate::module_inventory::parse_put(
                        t,
                        &loaded.world,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.close_containers {
                    script.push(crate::module_inventory::parse_close_container(
                        t,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.equips {
                    script.push(crate::module_inventory::parse_equip(
                        t,
                        &loaded.world,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.unequips {
                    script.push(crate::module_inventory::parse_unequip(
                        t,
                        &loaded.world,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.stealths {
                    script.push(crate::module_party::parse_stealth(
                        t,
                        view,
                        player,
                        &mut pending,
                    )?);
                }
                println!(
                    "take words: {}",
                    crate::module_inventory::take_words(&script, view)
                );
                println!(
                    "equip words: {}",
                    crate::module_inventory::equip_words(&script)
                );
            }
            if !a.buys.is_empty() || !a.sells.is_empty() || !a.close_stores.is_empty() {
                let view = loaded
                    .world
                    .module_view()
                    .cloned()
                    .context("the loaded world has no module view")?;
                for t in &a.buys {
                    script.push(crate::module_stores::parse_buy(
                        t,
                        &loaded.world,
                        &view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.sells {
                    script.push(crate::module_stores::parse_sell(
                        t,
                        &loaded.world,
                        &view,
                        player,
                        &mut pending,
                    )?);
                }
                for t in &a.close_stores {
                    script.push(crate::module_stores::parse_close(t, player)?);
                }
            }
            let level_plan = {
                let view = loaded
                    .world
                    .module_view()
                    .context("the loaded world has no module view")?;
                a.level.plan(player, view, &mut pending)?
            };

            if a.level.is_set() {
                level_plan.install(&mut loaded.world, player);
                print!(
                    "{}",
                    crate::module_levelup::render_before(&loaded.world, &level_plan)
                );
                script.extend(level_plan.commands.iter().cloned());
            }
            if !a.set_leaders.is_empty() {
                let view = loaded
                    .world
                    .module_view()
                    .context("the loaded world has no module view")?;
                for t in &a.set_leaders {
                    script.push(crate::module_party::parse_set_leader(
                        t,
                        view,
                        &mut pending,
                    )?);
                }
                println!(
                    "set-leader words: {}",
                    crate::module_party::set_leader_words(&script, view)
                );
            }
            let pazaak_play = crate::module_pazaak::parse(&a.pazaak)?;
            let mut party_auto = false;
            for p in &a.party_selects {
                match crate::module_party::parse_party_select(p)? {
                    crate::module_party::PartySelect::Auto => party_auto = true,
                    crate::module_party::PartySelect::At(c) => script.push(c),
                }
            }
            for p in &a.galaxy_picks {
                script.push(crate::module_galaxy::parse_galaxy_pick(p)?);
            }
            if party_auto && combined {
                bail!(
                    "`--party-select auto` cannot be combined with `--steer-follow` and `--dialogue-choose`"
                );
            }
            for r in &a.replies {
                script.push(crate::module_dialogue::parse_reply(r, player)?);
            }
            let mg = crate::module_minigame::parse(
                a.minigame_policy.as_deref(),
                &a.mg_inputs,
                &a.mg_aims,
            )?;
            script.extend(crate::module_minigame::scheduled(&mg.words, a.ticks));
            for t in &a.close_upgrades {
                script.push(crate::module_stores::parse_close_upgrade(t, player)?);
            }
            for t in &a.install_upgrades {
                script.push(crate::module_stores::parse_install_upgrade(
                    t,
                    player,
                    &mut pending,
                )?);
            }
            for t in &a.remove_upgrades {
                script.push(crate::module_stores::parse_remove_upgrade(
                    t,
                    player,
                    &mut pending,
                )?);
            }
            for t in &a.skip_nodes {
                script.push(crate::module_dialogue::parse_skip_node(t, player)?);
            }
            // Live words (a wait, or a name) are not script commands: the run
            // sends them itself (module live_words).
            let (live_cmds, mut script): (Vec<ScheduledCommand>, Vec<ScheduledCommand>) = script
                .into_iter()
                .partition(|c| crate::live_words::is_live_tick(c.tick));
            let mut live_cmds = live_cmds;
            let mut marks: Vec<(u64, crate::live_words::Mark)> = Vec::new();
            for w in &a.waits {
                let place: u64 = w.parse().unwrap_or(0);
                if !crate::live_words::is_live_tick(place) {
                    bail!("--wait wants a wait: after:..., not `{w}`");
                }
                marks.push((place, crate::live_words::Mark::Wait));
                live_cmds.push(ScheduledCommand {
                    tick: place,
                    id: cotoroid_protocol::CommandId(0),
                    // Never sent.
                    command: cotoroid_protocol::CoreCommand::SetLeader {
                        actor: cotoroid_protocol::EntityId::new(0, 0),
                    },
                });
            }
            if !a.seams.is_empty() || !a.mark_saves.is_empty() {
                let cfg = load_from_cwd(config_args)?.config;
                for (list, seam) in [(&a.seams, true), (&a.mark_saves, false)] {
                    for w in list {
                        let (tick, name) = w
                            .split_once(':')
                            .with_context(|| format!("`{w}` wants after:...:NAME"))?;
                        let place: u64 = tick.parse().unwrap_or(0);
                        if !crate::live_words::is_live_tick(place) {
                            bail!("--seam wants a wait: after:...:NAME, not `{w}`");
                        }
                        let path = crate::cotoroid_saves::destination(&cfg, name)?;
                        let name = name.to_owned();
                        marks.push((
                            place,
                            if seam {
                                crate::live_words::Mark::Seam { name, path }
                            } else {
                                crate::live_words::Mark::Save { name, path }
                            },
                        ));
                        live_cmds.push(ScheduledCommand {
                            tick: place,
                            id: cotoroid_protocol::CommandId(0),
                            // Never sent: the engine saves instead.
                            command: cotoroid_protocol::CoreCommand::SetLeader {
                                actor: cotoroid_protocol::EntityId::new(0, 0),
                            },
                        });
                    }
                }
            }
            let skips: Vec<String> = a
                .choose
                .iter()
                .filter_map(|w| w.strip_suffix(":skip"))
                .map(str::to_ascii_lowercase)
                .collect();
            let rules = a
                .choose
                .iter()
                .filter(|w| !w.ends_with(":skip"))
                .map(|w| crate::live_words::parse_choose(w))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let foreign_rules: std::collections::BTreeSet<String> = a
                .rule_elsewhere
                .iter()
                .map(|w| {
                    if w.ends_with(":skip") {
                        Ok(w.to_ascii_lowercase())
                    } else {
                        crate::live_words::parse_choose(w).map(|r| r.key())
                    }
                })
                .collect::<anyhow::Result<_>>()?;
            let mark_records = crate::chain_cmd::MarkRecords {
                digests: a
                    .mark_digests
                    .iter()
                    .filter_map(|w| w.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
                build: a.mark_build.clone(),
                tainted: a.mark_tainted,
            };
            let engine: Option<crate::live_words::Shared> = if live_cmds.is_empty() {
                (a.name_report.is_some() || !rules.is_empty() || !skips.is_empty()).then(|| {
                    let mut e = crate::live_words::Engine::new(
                        &[],
                        &[],
                        crate::module_deferred::Pending::default(),
                    )
                    .expect("an empty engine");
                    e.chatty = false;
                    e.set_rules(rules.clone());
                    e.set_skips(skips.clone());
                    std::rc::Rc::new(std::cell::RefCell::new(e))
                })
            } else {
                let mut e =
                    crate::live_words::Engine::new(&rewriter.specs, &live_cmds, pending.clone())?;
                let at = resumed.as_ref().map_or(0, |r| r.0.tick);
                let sidecar = match &resumed_path {
                    Some(p) => {
                        let side = crate::live_words::sidecar_path(p);
                        if side.is_file() {
                            let text = std::fs::read_to_string(&side)
                                .with_context(|| format!("cannot read {}", side.display()))?;
                            Some(
                                serde_json::from_str::<crate::live_words::Sidecar>(&text)
                                    .with_context(|| {
                                        format!("{} is not a wait state", side.display())
                                    })?,
                            )
                        } else {
                            None
                        }
                    }
                    None => None,
                };
                e.set_rules(rules.clone());
                e.set_skips(skips.clone());
                for (place, mark) in marks.drain(..) {
                    e.set_mark(place, mark);
                }
                e.end_seam.clone_from(&a.end_seam);
                e.lenient = a.segment_resume;
                e.foreign = foreign_rules.clone();
                e.fail_fast = a.fail_fast;
                e.stall = a.stall;
                e.begin(at, sidecar.as_ref())?;
                Some(std::rc::Rc::new(std::cell::RefCell::new(e)))
            };
            // A conversation the save left open has no start event in this run: name it for the
            // keyed replies and skips.
            if let (Some(e), Some(c)) = (
                engine.as_ref(),
                loaded.world.dialogue().and_then(|d| d.active.as_ref()),
            ) {
                e.borrow_mut().seed_open_conversation(c.id.0, &c.dialogue);
            }
            number_commands(&mut script, 1);
            let first_reply_id = u64::try_from(script.len())
                .unwrap_or(u64::MAX)
                .saturating_add(1);
            let globals_before = loaded.world.scripts().map(|s| s.globals.clone());
            let forced = a
                .force_transition
                .iter()
                .map(|f| crate::module_transition::parse_force(f))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let save_points = crate::cotoroid_saves::save_points(config_args, &a.save_at)?;
            let save_mode = !save_points.is_empty() || resumed.is_some() || engine.is_some();
            if save_mode && mg.policy.is_some() {
                bail!(
                    "--minigame-policy cannot be combined with --save-at or --from-cotoroid-save; replay its printed words instead"
                );
            }
            if save_mode && a.steer_follow.is_some() {
                bail!(
                    "--steer-follow cannot be combined with --save-at or --from-cotoroid-save; replay its printed --steer words instead"
                );
            }
            let save_plan = if !rules.is_empty() {
                None
            } else if party_auto {
                Some(DialoguePlan {
                    choices: a.dialogue_choose.clone().unwrap_or_default(),
                })
            } else {
                a.dialogue_choose.as_ref().map(|choices| DialoguePlan {
                    choices: choices.clone(),
                })
            };
            // The driver the last save-mode run ended with (a probe is continued
            // from it, `module_deferred::resolve_probing`).
            let last_driver: std::cell::RefCell<Option<cotoroid_core::world_save::DriverState>> =
                std::cell::RefCell::new(None);
            // One run of the script over `world` for `ticks` ticks, with the
            // dialogue, party and save settings of the command line. The real
            // run and the probes that resolve deferred entity words
            // (`module_deferred`) go through the same code; a probe passes no
            // save points and `quiet`.
            let probe_live: std::cell::RefCell<Option<crate::live_words::Shared>> =
                std::cell::RefCell::new(None);
            let exec = |world: World,
                        script: &[cotoroid_core::ScheduledCommand],
                        ticks: u64,
                        saves: &[crate::cotoroid_saves::SavePoint],
                        quiet: bool,
                        carry: Option<cotoroid_core::world_save::DriverState>|
             -> anyhow::Result<Executed> {
                if save_mode {
                    // A probe replays the live words on a copy that is reset when
                    // the probe starts again from the load.
                    let live = if quiet {
                        engine.as_ref().map(|e| {
                            let mut p = probe_live.borrow_mut();
                            if carry.is_none() || p.is_none() {
                                let mut c = e.borrow().clone();
                                c.chatty = false;
                                *p = Some(std::rc::Rc::new(std::cell::RefCell::new(c)));
                            }
                            p.clone().expect("set above")
                        })
                    } else {
                        engine.clone()
                    };
                    let saved = crate::cotoroid_saves::run(
                        world,
                        &crate::cotoroid_saves::SaveRun {
                            script,
                            end_tick: ticks,
                            plan: save_plan.as_ref(),
                            first_reply_id,
                            forced: &forced,
                            saves,
                            profile: &profile,
                            mod_set: content.mod_set_fingerprint(),
                            origin: origin.clone(),
                            resumed_driver: resumed.as_ref().and_then(|r| r.1.clone()),
                            resumed_at: resumed.as_ref().map(|r| r.0.tick),
                            live,
                            continue_driver: carry,
                            records: &mark_records,
                            dry_saves: a.dry_saves,
                            tick_hashes: a.tick_hashes,
                            party_auto,
                            pazaak_play,
                            quiet,
                        },
                    )?;
                    *last_driver.borrow_mut() = Some(saved.driver);
                    return Ok((
                        saved.report,
                        saved.world,
                        saved.replies,
                        saved.prompts,
                        saved.driven,
                    ));
                }
                Ok(match &a.dialogue_choose {
                    _ if party_auto || pazaak_play || mg.policy.is_some() => {
                        let plan = DialoguePlan {
                            choices: a.dialogue_choose.clone().unwrap_or_default(),
                        };
                        let mut driver =
                            crate::module_minigame::driver(party_auto, pazaak_play, mg.policy);
                        let run = run_with_dialogue_forced(
                            world,
                            script,
                            ticks,
                            &plan,
                            first_reply_id,
                            &mut driver,
                            &forced,
                        )?;
                        (run.report, run.world, run.replies, run.prompts, run.driven)
                    }
                    Some(choices) if combined => {
                        let follow = crate::module_control::parse_follow(
                            a.steer_follow.as_deref().unwrap_or_default(),
                            entry_z,
                        )?;
                        let run = crate::module_control::run_follow_with_dialogue(
                            world,
                            script,
                            follow,
                            ticks,
                            &DialoguePlan {
                                choices: choices.clone(),
                            },
                        )?;
                        if !quiet {
                            println!(
                                "follow steers ({}): {}",
                                run.steers.len(),
                                crate::module_control::steer_words(&run.steers)
                            );
                        }
                        (run.report, run.world, run.replies, run.prompts, Vec::new())
                    }
                    Some(choices) => {
                        let plan = DialoguePlan {
                            choices: choices.clone(),
                        };
                        if forced.is_empty() {
                            let (report, world, replies, prompts) =
                                run_with_dialogue(world, script, ticks, &plan, first_reply_id)?;
                            (report, world, replies, prompts, Vec::new())
                        } else {
                            let run = run_with_dialogue_forced(
                                world,
                                script,
                                ticks,
                                &plan,
                                first_reply_id,
                                &mut |_, _, _| Vec::new(),
                                &forced,
                            )?;
                            (run.report, run.world, run.replies, run.prompts, Vec::new())
                        }
                    }
                    None if !forced.is_empty() => {
                        let (report, world) = run_scheduled_forced(world, script, &forced, ticks)?;
                        (report, world, Vec::new(), Vec::new(), Vec::new())
                    }
                    None => {
                        let (report, world) = run_scheduled_keep(world, script, ticks)?;
                        (report, world, Vec::new(), Vec::new(), Vec::new())
                    }
                })
            };
            // Entity words that named nothing at the load (a creature a script
            // makes during the run) are looked up at their tick.
            if a.trial && !save_points.is_empty() {
                bail!("--trial cannot be combined with --save-at");
            }
            let script: Vec<ScheduledCommand> = if a.trial {
                let lo = resumed.as_ref().map_or(0, |r| r.0.tick);
                script
                    .into_iter()
                    .filter(|c| {
                        !(crate::module_deferred::has_placeholder(&c.command)
                            && (c.tick <= lo || c.tick > a.ticks))
                    })
                    .collect()
            } else {
                script
            };
            let mut deferred_refused = 0_usize;
            let script = if crate::module_deferred::describe(&script, &pending).is_none() {
                script
            } else {
                if let Some(line) = crate::module_deferred::describe(&script, &pending) {
                    println!("{line}");
                }
                let view = loaded
                    .world
                    .module_view()
                    .cloned()
                    .context("the loaded world has no module view")?;
                let resolution = crate::module_deferred::resolve_probing(
                    &script,
                    &pending,
                    &loaded.world,
                    |from, probe, ticks| {
                        // A save-mode probe is continued from the driver it ended
                        // with; any other run starts again from the loaded world.
                        *last_driver.borrow_mut() = None;
                        let world = exec(from.world, probe, ticks, &[], true, from.driver)?.1;
                        Ok(crate::module_deferred::Probe {
                            world,
                            driver: last_driver.borrow_mut().take(),
                        })
                    },
                    &|c| crate::module_deferred::godot_word(c, &view),
                )?;
                for line in &resolution.lines {
                    println!("{line}");
                }
                println!(
                    "deferred entity words: {} resolved, {} refused",
                    resolution.resolved, resolution.refused
                );
                deferred_refused = resolution.refused;
                resolution.script
            };
            if let (Some(e), Some(_)) = (&engine, &a.name_report) {
                e.borrow_mut().reporter = Some(crate::live_words::Reporter {
                    script: script.clone(),
                    lines: Vec::new(),
                });
            }
            let (report, world, generated, prompts, driven_party) =
                exec(loaded.world, &script, a.ticks, &save_points, false, None)?;
            if a.trace_scripts {
                print!("{}", crate::module_scripts::render_trace(&report.events));
            }
            if a.dialogue_trace {
                print!("{}", crate::module_dialogue::render_trace(&report.events));
            }
            if a.interact_trace {
                print!(
                    "{}",
                    crate::module_interact::render_trace(&report.events, &script)
                );
            }
            if !a.interacts.is_empty() || a.interact_trace {
                print!("{}", crate::module_interact::render_stats(&world));
            }
            if a.combat_trace {
                print!(
                    "{}",
                    crate::module_combat::render_trace(&report.events, &script)
                );
            }
            if a.item_trace {
                print!(
                    "{}",
                    crate::module_inventory::render_trace(&report.events, &script)
                );
            }
            if a.store_trace {
                print!(
                    "{}",
                    crate::module_stores::render_trace(&report.events, &script)
                );
            }
            if a.actions.action_trace {
                print!(
                    "{}",
                    crate::module_actions::render_trace(&report.events, &script)
                );
            }
            if a.actions.any() {
                print!("{}", crate::module_actions::render_stats(&world));
            }
            if !a.attacks.is_empty() || a.combat_trace {
                print!("{}", crate::module_combat::render_stats(&world));
                print!("{}", crate::module_ai::render_stats(&world));
            }
            if a.power_trace {
                print!("{}", crate::module_powers::render_trace(&report.events));
            }
            if a.power_trace || a.combat_trace {
                print!(
                    "{}",
                    crate::module_powers::render_stats(&world, &report.events)
                );
            }
            if a.effects_report {
                print!(
                    "{}",
                    crate::module_effects::render_run(&world, &report.events)
                );
            }
            let level_stats = world.level_up_stats();
            if a.level.is_set() || level_stats.taken_by_command + level_stats.taken_by_policy > 0 {
                print!(
                    "{}",
                    crate::module_levelup::render_run(&world, &report.events)
                );
            }
            if a.party_trace {
                print!(
                    "{}",
                    crate::module_party::render_trace(
                        &report.events,
                        &[script.clone(), driven_party.clone()].concat()
                    )
                );
            }
            if a.party_trace || !a.set_leaders.is_empty() || !a.party_selects.is_empty() {
                print!("{}", crate::module_party::render_stats(&world));
            }
            if a.galaxy_trace || !a.galaxy_picks.is_empty() {
                println!(
                    "galaxy-pick words: {}",
                    crate::module_galaxy::galaxy_pick_words(&script)
                );
            }
            if a.galaxy_trace {
                print!(
                    "{}",
                    crate::module_galaxy::render_trace(&report.events, &script)
                );
                print!("{}", crate::module_galaxy::render_stats(&world));
            }
            print!(
                "{}{}",
                crate::module_entities::render(&world),
                crate::module_entities::render_repute(&world)
            );
            if a.perception_trace {
                print!("{}", crate::module_perception::render_trace(&world));
            }
            if a.perception_report {
                print!("{}", crate::module_perception::render_load(&loaded.report));
                print!("{}", crate::module_perception::render_run(&world, a.ticks));
            }
            if a.transition_trace {
                print!("{}", crate::module_transition::render_trace(&report.events));
            }
            if a.presentation_trace {
                print!(
                    "{}",
                    crate::module_presentation::render_trace(&report.events)
                );
            }
            if a.anim_trace {
                print!("{}", crate::module_anim::render_trace(&report.events));
            }
            print!("{}", crate::module_transition::render_minigame(&world));
            print!("{}", crate::module_transition::render_game_end(&world));
            print!("{}", crate::module_pazaak::render(&world));
            print!(
                "{}",
                crate::module_minigame::render_play(&world, &report.events)
            );
            print!("{}", crate::module_minigame::render_sent(&driven_party));
            print!("{}", crate::module_presentation::render_run(&world));
            let ts = world.transition_stats();
            if a.transition_trace || ts.performed > 0 || !ts.refused.is_empty() {
                print!("{}", crate::module_transition::render_stats(&world));
            }
            print!(
                "{}",
                crate::module_scripts::render_script_run(
                    &loaded.report.scripts,
                    world.script_stats(),
                    &report,
                    a.top
                )
            );
            print!(
                "{}",
                crate::module_scripts::render_animation_counters(&world)
            );
            print!("{}", crate::module_items::render_run(&world));
            print!("{}", crate::module_stores::render_run(&world));
            print!(
                "{}",
                crate::module_objects::render_run(&world, &report.events)
            );
            if let Some(how) = &a.state_report {
                print!(
                    "{}",
                    crate::module_state::render_state(&world, &report.snapshot, how == "all")
                );
            }
            if a.inventory {
                print!("{}", crate::module_inventory::render_inventory(&world));
            }
            print!(
                "{}",
                crate::module_control::render_control_run(&world, &report)
            );
            if a.blocking_report {
                print!("{}", crate::module_blocking::render_load(&loaded.report));
                print!("{}", crate::module_blocking::render_bodies(&world));
            }
            print!("{}", crate::module_blocking::render_run(&world));
            if a.dialogue_choose.is_some() {
                print!(
                    "{}",
                    crate::module_dialogue::render_answers(&generated, &prompts)
                );
            }
            print!(
                "{}",
                render_dialogue_summary(&world, globals_before.as_ref())
            );
            if let Some((moves, off)) =
                crate::module_control::player_moves_off_mesh(&world, &report.events)
            {
                println!("player moves: {moves}, ending off the walkable mesh: {off}");
            }
            {
                let skip = resumed.as_ref().map_or(0, |r| r.0.tick);
                let counted: Vec<ScheduledCommand> = script
                    .iter()
                    .filter(|c| c.tick > skip && c.tick <= a.ticks)
                    .cloned()
                    .collect();
                let engine_ref = engine.as_ref().map(|e| e.borrow());
                let summary = crate::live_words::summarize(
                    &counted,
                    &driven_party,
                    engine_ref.as_deref(),
                    &report.events,
                    a.ticks,
                );
                print!("{}", summary.text);
                let unfinished = if a.partial { 0 } else { summary.unfinished };
                if summary.fails(deferred_refused, a.partial) {
                    println!(
                        "words: FAILED ({} rejected, superseded or failed, {unfinished} unfinished, {deferred_refused} deferred words refused)",
                        summary.bad
                    );
                    exit = ExitCode::FAILURE;
                }
            }
            // (ADR-0028 amendment 10) A self-only power a script aimed elsewhere
            // lands on the aimed creature; each one is
            // printed so a chain run can see it. It does not fail the run: the
            // content's own combat AI aims personal buffs at its foe. The party
            // tactician never does; its tests check that.
            let turns = &world.power_stats().self_only_turns;
            if !turns.is_empty() {
                for t in turns {
                    let aimed = match t.aimed {
                        cotoroid_core::CastTarget::Object(e) => format!("#{}", e.index),
                        cotoroid_core::CastTarget::Location(_) => "a place".to_owned(),
                    };
                    println!(
                        "self-only: tick {} #{} power {} aimed at {aimed}, landed there, not on the caster (via {}, script {})",
                        t.tick,
                        t.caster.index,
                        t.spell,
                        t.via,
                        if t.script.is_empty() { "-" } else { &t.script },
                    );
                }
                println!(
                    "self-only: {} casts landed on what the script aimed at, not on the caster",
                    turns.len()
                );
            }
            if let (Some(path), Some(e)) = (&a.name_report, &engine) {
                let lines = e
                    .borrow()
                    .reporter
                    .as_ref()
                    .map(|r| {
                        r.lines.join(
                            "
",
                        )
                    })
                    .unwrap_or_default();
                std::fs::write(
                    path,
                    lines
                        + "
",
                )
                .with_context(|| format!("cannot write {}", path.display()))?;
            }
            if let Some(path) = &a.events_out {
                crate::events_out::write_events(path, &report.events)?;
                println!(
                    "events written: {} lines to {}",
                    report.events.len(),
                    path.display()
                );
            }
            let player_view = report.snapshot.entities.first();
            println!("events: {}", report.events.len());
            if let Some(p) = player_view {
                println!("player: {} mm facing {}", mm(p.position), p.facing.0);
            }
            println!("ticks={} hash={}", world.tick().0, report.hash);
            if a.hash_neutral {
                println!(
                    "neutral-hash={}",
                    cotoroid_core::version_neutral_hash(&report.events, &report.snapshot)?
                );
            }
        }
    }
    Ok(exit)
}

/// The dialogue counters, the final journal and the globals that changed
/// since the load (empty when scripts are off).
fn render_dialogue_summary(world: &World, before: Option<&Globals>) -> String {
    let (Some(stats), Some(state)) = (world.dialogue_stats(), world.scripts()) else {
        return "dialogue: scripts off\n".to_owned();
    };
    let changed = before.map_or_else(Vec::new, |b| {
        crate::module_dialogue::globals_changed(b, &state.globals)
    });
    let mut out = crate::module_dialogue::render_stats(stats);
    out.push_str(&crate::module_dialogue::render_state_changes(
        world.journal().unwrap_or(&BTreeMap::new()),
        &changed,
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
    use cotoroid_protocol::EntityId;

    fn synthetic_loaded() -> LoadedModule {
        let manager = synthetic::manager().unwrap();
        load_module(&manager, SYNTHETIC_MODULE, 0).unwrap()
    }

    #[test]
    fn points_and_moves_parse() {
        assert_eq!(parse_point("1,-2", 7).unwrap(), Position::new(1, -2, 7));
        assert_eq!(parse_point(" 1, 2 ,3", 7).unwrap(), Position::new(1, 2, 3));
        assert!(parse_point("1", 0).is_err());
        assert!(parse_point("1.5,2", 0).is_err());
        let m = parse_move("5:10,20", EntityId::new(0, 0), 3).unwrap();
        assert_eq!(m.tick, 5);
        assert!(parse_move("x:1,2", EntityId::new(0, 0), 0).is_err());
        assert!(parse_move("1,2", EntityId::new(0, 0), 0).is_err());
    }

    #[test]
    fn load_summary_has_counts_and_trace() {
        let loaded = synthetic_loaded();
        let text = render_load(&loaded, "synthetic", true);
        assert!(
            text.contains("rooms: 4 (placeholder 1, without walkmesh 0, empty walkmesh 0)"),
            "{text}"
        );
        assert!(
            text.contains("git objects: 10 (creature=1 door=1 placeable=2"),
            "{text}"
        );
        assert!(text.contains("entities: 11 (with model 3"), "{text}");
        assert!(text.contains("degenerate 1"), "{text}");
        assert!(text.contains("thin polygons: "), "{text}");
        assert!(
            text.contains("transition edges: 16 (unmatched 0)"),
            "{text}"
        );
        assert!(
            text.contains("entry: (500, 500, 0) mm on walkable face"),
            "{text}"
        );
        assert!(
            text.contains("trace: module.ifo <- synthetic (layer 1)"),
            "{text}"
        );
        assert!(text.contains("trace: syn_s.uts <- not found"), "{text}");
        assert!(!render_load(&loaded, "synthetic", false).contains("trace:"));
    }

    #[test]
    fn path_and_far_points() {
        let loaded = synthetic_loaded();
        let text = render_path(
            &loaded,
            loaded.report.entry,
            Position::new(11_500, 3_500, 0),
        );
        assert!(text.contains("corner: (11500, 3500, 1000) mm"), "{text}");
        let off = render_path(&loaded, loaded.report.entry, Position::new(3_500, 500, 0));
        assert!(off.contains("path: none (GoalOffMesh)"), "{off}");
        let far = far_points(&loaded, 2);
        // The synthetic area is 12 m wide, so picks 20 m apart leave one.
        assert_eq!(far.len(), 1);
        assert!(far[0].1 > 10_000, "path length {}", far[0].1);
        assert!(
            far[0].0.x_mm > 9_000,
            "the farthest point is in room 2: {far:?}"
        );
    }
}

#[cfg(test)]
mod dialogue_args_tests {
    use super::*;
    use clap::Parser;
    use cotoroid_core::load_module_with;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    #[derive(Debug, Parser)]
    struct Wrapper {
        #[command(flatten)]
        run: RunArgs,
    }

    fn parse(args: &[&str]) -> Result<RunArgs, clap::Error> {
        let mut argv = vec!["t", "m", "--ticks", "10"];
        argv.extend_from_slice(args);
        Wrapper::try_parse_from(argv).map(|w| w.run)
    }

    #[test]
    fn dialogue_choose_takes_a_comma_list_of_indices() {
        let a = parse(&["--dialogue-choose", "0,2,1"]).unwrap();
        assert_eq!(a.dialogue_choose, Some(vec![0, 2, 1]));
        let one = parse(&["--dialogue-choose", "3"]).unwrap();
        assert_eq!(one.dialogue_choose, Some(vec![3]));
        assert_eq!(parse(&[]).unwrap().dialogue_choose, None);
        assert!(parse(&["--dialogue-choose", "a"]).is_err());
        assert!(parse(&["--dialogue-choose", "-1"]).is_err());
    }

    #[test]
    fn anim_trace_is_a_plain_flag() {
        assert!(parse(&["--anim-trace"]).unwrap().anim_trace);
        assert!(!parse(&[]).unwrap().anim_trace);
    }

    #[test]
    fn reply_is_repeatable_and_conflicts_with_dialogue_choose() {
        let a = parse(&["--reply", "5:1:0", "--reply", "9:2:1", "--dialogue-trace"]).unwrap();
        assert_eq!(a.replies, vec!["5:1:0", "9:2:1"]);
        assert!(a.dialogue_trace);
        assert!(parse(&["--reply", "5:1:0", "--dialogue-choose", "0"]).is_err());
    }

    #[test]
    fn from_save_replaces_the_module_name_and_conflicts_with_it() {
        let full = |args: &[&str]| {
            let mut argv = vec!["t"];
            argv.extend_from_slice(args);
            Wrapper::try_parse_from(argv).map(|w| w.run)
        };
        let a = full(&["--from-save", "0123abcd", "--ticks", "5"]).unwrap();
        assert_eq!(a.common.from_save.as_deref(), Some("0123abcd"));
        assert!(a.common.module.is_none());
        assert!(full(&["m", "--from-save", "0123abcd", "--ticks", "5"]).is_err());
        assert!(full(&["--ticks", "5"]).is_err());
        let c = full(&["m", "--ticks", "5", "--seed", "3"]).unwrap();
        assert_eq!(c.common.common().module, "m");
        assert_eq!(c.common.common().seed, 3);
    }

    #[test]
    fn dialogue_run_without_scripts_reports_scripts_off_and_no_replies() {
        let manager = synthetic::manager().unwrap();
        let loaded =
            load_module_with(&manager, SYNTHETIC_MODULE, 0, &LoadOptions::default()).unwrap();
        let before = loaded.world.scripts().map(|s| s.globals.clone());
        let (report, world, generated, prompts) =
            run_with_dialogue(loaded.world, &[], 30, &DialoguePlan { choices: vec![0] }, 1)
                .unwrap();
        assert!(generated.is_empty() && prompts.is_empty());
        assert!(!report.hash.is_empty());
        let text = render_dialogue_summary(&world, before.as_ref());
        // The bare synthetic stack has no nwscript.nss: scripts are off.
        assert!(text.starts_with("dialogue: scripts off"), "{text}");
        let answers = crate::module_dialogue::render_answers(&generated, &prompts);
        assert_eq!(answers, "reply words (0): \n");
    }
}
