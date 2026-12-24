// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use cotoroid_content::plot::{EdgeKind, NodeId, PlotGraph, ReplyEffects};
use cotoroid_protocol::{
    ActionKind, ActionPhase, ActionTargetView, Affordance, AttackEndReason, AttackMode,
    AttackRefusal, CharacterStatusView, CommandOutcome, ConversationId, CoreCommand, CoreEvent,
    DamagePrevented, DefaultAction, EffectivenessView, EntityId, EntityKind, FaceClass,
    GalaxyMapView, HintAlternative, HintAttack, HintReason, HintVerdict, ItemId, ItemOptionsView,
    ItemUseCategory, ItemView, LevelUpChoices, LevelUpOptionsView, LockRefusal, ObjectAction,
    PlayContext, Position, Query, QueryResult, QueueMode, RejectReason, ScriptHook, ScriptObject,
    ScriptSource, TakeRefusal, WalkmeshView,
};

use crate::binding::EntityBinder;
use crate::decision::{CandidateScore, ChosenAction, Decision, DecisionReason, GoalInfo};
use crate::goals::AlignmentLean;
use crate::observation::{Observation, holds_party};
use crate::policy::Policy;
use crate::recording::POLICY_VERSION;
use crate::scenario::{BuildPlan, ScenarioConfig, StartKind};

/// `skills.2da` row of Security (the one skill the unlock logic reads; the
/// player options in `docs/PLAYTEST.md` use the same row).
const SKILL_SECURITY_ROW: i32 = 6;
/// `INVENTORY_SLOT_*` numbers (ADR-0025) of the body and the right-hand weapon.
const SLOT_BODY: u8 = 1;
const SLOT_RIGHT_WEAPON: u8 = 4;
/// The left-hand weapon, which the bot never fills.
const SLOT_LEFT_WEAPON: u8 = 5;
/// The worn slots besides the body and the main hand: head 0, hands 3, left
/// arm 7, right arm 8, implant 9, belt 10. The off-hand weapon slot (5) is
/// left empty on purpose: a second weapon there is dual wielding, which costs
/// attack bonus, and it is not a safe upgrade.
const WEARABLE_SLOTS: [u8; 6] = [0, 3, 7, 8, 9, 10];
/// (route-v145) The slots whose items the game's comparison says nothing of
/// and the bot ranks by their number: head, hands, implant, belt.
const RANKED_SLOTS: [u8; 4] = [0, 3, 9, 10];
/// (route-v146) The protective powers a leader casts in one fight once it is
/// taking blows, and what counts as that: this share of its hit points lost
/// within a round.
const BUFFS_UNDER_BLOWS: usize = 2;
const UNDER_BLOWS_PERCENT: i32 = 10;
/// (route-v145) The longest wait at a screen a script keeps black.
const BLACK_WAIT_TICKS: u64 = 600;

/// Progress retry signature excluding transient counters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProgressSignature {
    pub module: String,
    pub journal_count: usize,
    pub party: Vec<EntityId>,
    pub live_creatures: usize,
    /// The doors that bar no way: open, or broken down (route-v189).
    pub open_doors: BTreeSet<EntityId>,
    pub dialogue_node: Option<(u64, u32)>,
    /// (route-v29) How many kinds of item the leader has ever held: a new
    /// one (a key from a desk) gives a door spent before another try.
    pub kinds_held: usize,
}

/// (route-v39) Ticks an order on a locked target may run before the target
/// is given up (the runner stops a run idle for 3,600).
const LOCK_COMMIT_TICKS: u64 = 1_200;
/// (route-v51) How much farther than a bursting creature's reach the leader
/// keeps: the creature drifts closer between two looks.
/// (route-v52) Ticks after a hurt from the world (a vent, a trap) during
/// which the party does not wait for regeneration where it stands.
const WORLD_HURT_TICKS: u64 = 240;
/// (route-v52, v67) Ticks a walk into a trigger may take (a level's
/// width at a walk, with stops).
const TRIGGER_WALK_TICKS: u64 = 6_000;
/// (route-v52, v67) How near the stand point a walk into a trigger
/// ends (1.5 m was outside the shape).
const TRIGGER_NEAR_MM: i64 = 300;
/// (route-v52) Move orders a transition walk gives again before it ends (an
/// order with no path does not take).
const WALK_REISSUES: u32 = 5;
/// (route-v85) A walk order this old that has not moved the leader was blocked.
const WALK_BLOCKED_TICKS: u64 = 120;

/// (route-v85) How far (mm) an order against a shut door still slides the
/// leader along it; one that went further is no blocked walk.
const WALK_SLIDE_MM: i64 = 4_000;
/// (route-v85) How many walks to one trigger a conversation may cut short in a
/// visit and still be no try.
const TALK_CUTS: u32 = 6;
/// (route-v52) A container this far beyond a bursting creature's reach and
/// margin is left alone while it lives.
const LOOT_BURST_EXTRA_MM: u32 = 2_000;
/// (route-v52) Walks into one transition trigger per module visit.
const TRIGGER_WALKS: u32 = 3;

/// (route-v64) How many module changes away a chain site may lie and still
/// count before a chain is judged tried to the end.
const CHAIN_SITE_HOPS: u32 = 3;

/// (route-v64) How often a visit walks into a plot trigger (one the plot
/// itself does not need opened).
const PLOT_TRIGGER_WALKS: u32 = 1;
/// (route-v77) Ticks between two plain tries of one locked object by the same
/// leader (10 s).
const LOCK_RETRY_TICKS: u64 = 600;
/// (route-v83) How many plain tries of one locked object by one member may be
/// called off on the way and still not count as tries.
const MAX_LOCK_TRIES_CALLED_OFF: u32 = 3;
/// (route-v104) Clicks on the map console a scene may call off on one visit
/// and still not count as tries.
const MAX_CONSOLE_CUTS: u32 = 40;
/// (route-v98) Walks to a door a script may call off before the door is left
/// alone until the world changes.
const MAX_DOOR_CUTS: u32 = 3;
/// (route-v98) How near the outline of a transition trigger a door stands
/// that closes the way to it (KotOR II's stand within 3 m).
const DOOR_BEFORE_TRIGGER_MM: i64 = 3_500;
/// (route-v78) Below this share of its hit points the leader uses the
/// strongest healing item.
const STRONG_HEAL_PERCENT: i32 = 40;
/// (route-v167) From this many healing units on, none is saved up.
const HEAL_PLENTY_UNITS: u32 = 60;
/// (route-v171) The same for a leader who is alone, whom nobody else heals.
const HEAL_PLENTY_ALONE_UNITS: u32 = 30;
/// (route-v182) How long after a change of body gear the powers are read anew.
const BODY_SETTLES_TICKS: u64 = 4;
/// (route-v168) A foe this near that did this much damage is fought first, if it
/// did this many times as much for its hit points as the one fought.
const BANE_WITHIN_MM: u64 = 5_000;
const BANE_DEALT: i64 = 60;
const BANE_TIMES: i64 = 2;
/// (route-v77) Ticks between two such changes of lead (10 s).
const FIGHT_LEAD_TICKS: u64 = 600;
/// (route-v77) A module left this soon after a walk into a plot trigger was
/// left by it (10 s).
const PLOT_EXIT_TICKS: u64 = 600;
/// (route-v61) Orders for one transition in a visit before it counts as a
/// route that failed (a far door is ordered once and walked to; one that
/// refuses is ordered again and again).
const TRANSITION_GIVE_UP_ORDERS: u32 = 30;
/// (route-v52) Clicks in vain on a locked door after which what opens it by
/// script is a goal.
const OPENER_AFTER_CLICKS: u32 = 2;
/// (route-v54) Steps away from a bursting creature that cut the walk to one
/// target short before the target is given up for the visit.
const BURST_GIVE_UP: u32 = 3;
/// (route-v51) Entries into one module with no plot change between, after
/// which a door into it goes behind every other goal.
const LOOP_ENTRIES: u32 = 3;
const BURST_MARGIN_MM: u64 = 2_500;
/// (route-v53) Bursting creatures this far beyond reach and margin count when
/// the step away is planned.
const BURST_WATCH_MM: u64 = 6_000;
/// (route-v53) Within reach plus this, a step under way is planned again.
const BURST_REPLAN_MM: u64 = 1_500;
/// (route-v51) How far a step away from a bursting creature goes.
const BURST_STEP_MM: i64 = 7_000;
/// (route-v51) How long a step away is walked before another is ordered.
const BURST_STEP_TICKS: u64 = 120;
/// (route-v57) How far a creature that bursts may float to be shot at.
const SHOOT_RANGE_MM: i64 = 20_000;
/// (route-v57) How far the last one may float before the weapon the ranged
/// one replaced is wielded again.
const SHOOT_RELEASE_MM: i64 = 30_000;
/// (route-v57) Attack orders on one bursting creature before it is left.
const SHOOT_GIVE_UP: u32 = 6;
/// (route-v58) Containers out of reach in one world state before a shut
/// door toward them is clicked (one alone may be a fluke of the path).
const LOOT_DOOR_AFTER: usize = 2;
/// (route-v57) How long an equip ordered to shoot is waited for.
const SHOOT_EQUIP_TICKS: u64 = 60;
/// (route-v51) How long after one use of a worn item's power on a foe the
/// next may be ordered (about a combat round and a half).
const ITEM_POWER_TICKS: u64 = 270;

/// (route-v72) Ticks between two uses of worn items that work on their user
/// only (30 seconds).
const SELF_POWER_TICKS: u64 = 1_800;

/// (route-v88) Ticks between two uses of pack items with one tag that a
/// leader who fights alone takes (2 minutes).
const STIM_TICKS: u64 = 7_200;
/// (route-v39) The most plain uses the explorer orders on one placeable in
/// one module visit.
const MAX_PLACEABLE_USES: u32 = 6;
/// Ticks a body is left alone after a `TakeAll` was refused as not open, and
/// how many refusals the bot puts up with for one body.
const TAKE_RETRY_TICKS: u64 = 12;
const MAX_TAKE_REFUSALS: u32 = 8;

/// The most clicks the bot spends on one door whose fail-to-open script it
/// watches, over the whole run.
const MAX_HOOK_CLICKS: u32 = 12;

/// How many `Interact` orders a body gets before the policy leaves it
/// (policy v10): an approach that fails three times is not tried again.
const BODY_TRIES: u32 = 3;

/// Ticks to wait per earlier click before the next one, unless the script
/// behaved differently the last time.
const HOOK_BACKOFF_PER_CLICK: u64 = 30;
/// A hostile that could not be reached is left alone until the world changes;
/// an approach that has not ended after this many ticks counts as failed.
/// Level-ups the bot tries per character with none taken (each one is a query
/// and a command).
const MAX_LEVEL_UP_ATTEMPTS: u32 = 8;
const HUNT_GIVE_UP_TICKS: u32 = 3000;
/// Getting this much nearer to an intent's target (mm) restarts its
/// give-up count (policy v35): a long walk to a far door is progress.
const INTENT_PROGRESS_MM: i64 = 1_000;
/// A hostile an approach failed on is tried again after this many ticks even
/// if nothing in the world changed.
const HOSTILE_RETRY_TICKS: u64 = 600;
/// Healing units kept back while the leader is above [`HEAL_RESERVE_PERCENT`]
/// of the maximum hit points (the next module may start with a fight).
const HEAL_RESERVE_UNITS: u32 = 1;
/// How far back the biggest hit counts for the heal trigger.
const HIT_MEMORY_TICKS: u64 = 1500;
/// A prevented hit (the minimum-hit-points flag) keeps the leader from being
/// healed for this many ticks; after that the guard is taken as lifted.
const GUARD_MEMORY_TICKS: u64 = 900;
/// The heal trigger is this many times the biggest recent hit, between
/// [`HEAL_FLOOR_PERCENT`] and [`HEAL_CEILING_PERCENT`] of the maximum.
const HEAL_HIT_MULTIPLE: i32 = 4;
const HEAL_FLOOR_PERCENT: i32 = 50;
const HEAL_CEILING_PERCENT: i32 = 80;
/// Below this share of the maximum hit points even the reserve is spent.
const HEAL_RESERVE_PERCENT: i32 = 20;
/// While no fight is on, the leader is healed below this share of the maximum
/// (a fight starts with the most hit points the pack can give).
const TOP_UP_PERCENT: i32 = 70;
/// (route-v45) The top-up while the pack holds a good stock of healing
/// ([`HEAL_WANT_UNITS`] or more): the owner starts each fight whole.
const TOP_UP_STOCKED_PERCENT: i32 = 70;
/// How long a heal order stands before it is given again.
const HEAL_ORDER_TICKS: u64 = 400;
/// A free item (ADR-0047) is allowed once per round in combat, and after a
/// refusal it is asked again this much later.
const FREE_ITEM_ROUND_TICKS: u64 = 180;
const FREE_ITEM_RETRY_TICKS: u64 = 30;
/// A tough hostile farther than this that is not in combat is not engaged.
const ENGAGE_DISTANCE_MM: u64 = 12_000;
/// (route-v43) Beyond this a hostile that has not hit the party is not
/// engaged, whatever it is doing.
const PURSUE_MAX_MM: u64 = 30_000;
/// (route-v43) After this long with no journal change, party change, death or
/// experience, the hostiles left in the module are hunted before the explorer
/// runs: a group that never moves (the Gamorreans at Zaalbar's cage) stands
/// between the party and its goal, and the explorer never runs dry.
const STALL_HUNT_TICKS: u64 = 6_000;
/// (route-v43) How often the stall mark is read.
const STALL_CHECK_TICKS: u64 = 120;
/// Conversations started again with one creature whose menu had untried replies.
const MAX_RETALKS: u32 = 6;
/// Times a reply is picked for its effects before the others are tried
/// (policy v13).
const REPLY_REPEAT_CAP: u32 = 3;

/// (route-v66) Ticks the bot waits for the conversation of a skilled
/// member's talk to open once the walk is over.
const SKILL_TALK_OPENS_TICKS: u32 = 10;

/// (route-v67) Ticks a used object's script is given to start something.
const USE_SETTLE_TICKS: u64 = 3;

/// (route-v66) Times every reply of a menu was chosen over the whole visit
/// before the menu is left: a console whose replies end the conversation and
/// open it again starts each conversation afresh.
const MENU_REPEAT_CAP: u32 = 2 * REPLY_REPEAT_CAP;
/// Ticks a spoken line is heard before it is skipped (policy v15): scripted
/// beats that hang on the first moments of a line still run.
const SKIP_LINE_AFTER_TICKS: u64 = 60;
/// The leader counts as at a place it was sent to within this distance.
const EXPLORE_NEAR_MM: i64 = 1_500;
/// A trip to another module for a carrier or a merchant (policy v17) is made
/// only when the module is at most this many doors away,
const SEEK_MAX_HOPS: u32 = 4;
/// and for at most this many module changes in a run, so that a carrier that
/// cannot be had does not keep the leader walking between modules.
const SEEK_CHANGE_BUDGET: u32 = 12;
/// The party's hit points (percent of its maximum) below which the leader
/// goes back to a healer of this module (route-v26).
const HEALER_HP_PERCENT: i32 = 70;
/// Below this the leader also walks to a healer in another module.
const HEALER_TRIP_HP_PERCENT: i32 = 50;
/// The most doors a trip to a healer may take.
const HEALER_MAX_HOPS: u32 = 2;
/// Trips to a healer in another module in a run.
const HEALER_TRIP_BUDGET: u32 = 6;
/// (route-v47) A hostile nearer than this keeps the party from a healer.
const HEALER_HOSTILE_CLEAR_MM: u64 = 30_000;
/// Visits in a row that healed nobody, after which a healer is left alone.
const HEALER_FAILED_VISITS: u32 = 2;
/// How many conversation steps ahead a reply is searched for a heal.
const HEAL_REPLY_LOOKAHEAD: u8 = 8;
/// (route-v50) Bash orders given on one locked object before it is left.
const MAX_BASH_ATTEMPTS: u32 = 4;
/// (route-v81) Hits in a row that take nothing off a locked object before
/// bashing it is given up with what the leader holds.
const BLUNT_HITS: u32 = 5;
/// (route-v166) The credits from which spare gear is broken down for its pieces
/// and not sold: medpacs for a planet cost a tenth of it.
const BREAK_DOWN_CREDITS: u32 = 20_000;
/// (route-v85) How often a member takes the plan's cutter to one door, and the
/// ticks a try may last.
const CUTTER_TRIES: u32 = 3;
const CUTTER_TICKS: u64 = 3_600;
/// (route-v85) Ticks an order waits behind the attack round under way (a round
/// is 180 ticks).
const ROUND_WAIT_TICKS: u32 = 240;
/// (route-v50) Ticks after a Bash order during which a hostile out of sight
/// is not pursued.
const BASH_FOCUS_TICKS: u64 = 1_200;
/// Visits to a module for an item it holds before the bot stops going there for
/// it: the holder may be out of reach, or may not give it up (policy v19).
const MAX_ITEM_VISITS: u32 = 2;
/// Healing units in the pack below which the bot looks for a store, the
/// number it buys up to, and the ticks a store window is kept open (policy
/// v15; route-v23 raised 3 and 8 to 5 and 14: runs died in the Undercity with
/// hundreds of credits and no medpacs; route-v32 raised them to 8 and 20 and
/// route-v33 to 10 and 30:
/// parties ran out of medpacs in the Lower Sewers and the garage).
/// (route-v45) The size of a cell of the looted set, in millimetres.
const SPOT_MM: i64 = 500;
/// (route-v45) A far container with a living hostile this close (millimetres)
/// is not swept.
const SWEEP_GUARD_MM: i64 = 15_000;
/// (route-v45) How long of each module visit the container sweep may take
/// (60 ticks a second): ten minutes.
const SWEEP_BUDGET_TICKS: u64 = 36_000;
/// (route-v45) Credits enough for a restocking trip to a store while the
/// healing stock is short of [`HEAL_STOCK_UNITS`] but not low.
const RESTOCK_CREDITS: u32 = 500;
const HEAL_WANT_UNITS: u32 = 12;
/// (route-v39) Dry store visits, with the same healing units and credits,
/// after which healing no longer draws the bot to a store.
const HEAL_DRY_VISITS: u32 = 2;
/// (route-v45) The healing stock a store visit buys up to (the stock kept
/// 20 to 33 medpacs through Taris).
const HEAL_STOCK_UNITS: u32 = 30;
/// (route-v147) The most units ordered at once of what a store sells without
/// limit: it refuses an order above the item's stack size (99 for most), and
/// a refused order ends the visit.
const ORDER_UNITS: u32 = 50;
const SHOP_MAX_TICKS: u32 = 120;
/// (route-v37) Store visits that sell nothing before a `@credits` target is
/// given up.
const CREDIT_DRY_VISITS: u32 = 2;
/// While an ally fights, only a hostile this close (or one that hit the
/// leader) is engaged.
const CLOSE_DISTANCE_MM: u64 = 4_000;
/// How long a hit counts as "it attacks me".
const ATTACKED_MEMORY_TICKS: u64 = 900;
/// The most ticks per module the leader waits for an ally to finish a fight.
const ALLY_HOLD_TICKS: u64 = 1_500;
/// Ticks the leader gives a creature it has just talked to (a repaired droid
/// is handed its fight by a script).
const ALLY_GRACE_TICKS: u64 = 900;
/// The grace applies when a living hostile stands within this distance.
const GRACE_HOSTILE_MM: u64 = 15_000;
/// Observations (two per tick) after which an attack order that shows no
/// action is given again.
const ATTACK_ORDER_IDLE_OBSERVATIONS: u32 = 6;
/// Healing units are held back in a module that is more than this many module
/// changes from the destination (policy v7): the opening of the
/// Endar Spire keeps the leader above zero hit points by script and a unit used
/// there is lost, because the leader enters the next module at 1 hit point
/// again.
const HEAL_HOLD_HOPS: u32 = 2;
/// A hostile with at least this many hit points takes the weapon swap (about
/// five hits of a pistol): the early foes of the content have 12 to 15.
const TOUGH_FOE_HP: i32 = 20;
/// (route-v103) The hit points of the foes in sight, together, from which a
/// fight is worth a stim though the leader has companions.
const HARD_FIGHT_HP: i32 = 300;
/// (route-v105) How far off the weakest of several foes may stand to be fought
/// before the nearest.
const WEAKEST_WITHIN_MM: u64 = 12_000;
/// (route-v46) A side talk whose conversation can end in a fight waits while
/// the speaker has more than this share (percent) of the party's summed most
/// hit points: a lone fighter that outlasts half the party wins the fight the
/// talk starts. The owner went in ready; the bot comes back stronger.
const RISKY_TALK_PERCENT: i32 = 50;
/// Equip orders for one member, item and slot before the basics rule gives up.
const GEAR_EQUIP_TRIES: u32 = 6;
/// (route-v113) Failed ways to a container before it is left for good.
const PATHLESS_TRIES: u32 = 3;
/// A grenade is thrown at a group at least this far and at most this far
/// from the leader (millimetres).
/// Route-v26: from the safe distance (was 8 m: a pack that charges is never
/// that far away once it is in view, and one run died carrying 18 grenades);
/// the party-member check keeps the thrower out of the blast.
const GRENADE_MIN_MM: i64 = 4_500;
const GRENADE_RANGE_MM: i64 = 15_000;
/// No party member within this distance of the place aimed at (route-v23:
/// the 4 m blast of which reaches friends, plus half
/// a metre).
const GRENADE_SAFE_MM: i64 = 4_500;
/// Hostiles within this distance of the target count as one group
/// (millimetres; route-v23: the 4 m blast radius).
const GRENADE_RADIUS_MM: i64 = 4_000;
/// The talent category of an item power that cures poison (route-v22): the
/// `category` of the `spells.2da` row the antidote's cast-spell property
/// names, as `0x1408` is the medpac's (`ItemUseCategory::HealingItem`).
const CURE_POISON_TALENT: i32 = 0x1048;
/// Cures the bot keeps in the pack when a store sells them.
const CURE_BUY_TARGET: u32 = 3;
/// Hostiles in a group (the target included) that are worth a grenade.
const GRENADE_GROUP: usize = 2;
/// Ticks after a throw before another one.
const GRENADE_COOLDOWN_TICKS: u64 = 120;
/// A companion below this share of its hit points counts as low (policy v9).
const MEMBER_HEAL_PERCENT: i32 = 35;
/// The attack modes tried for a new attack order, in turn: the first one the
/// leader is not known to be refused (no rank, or the wrong weapon kind) is
/// used for the first round (policy v9). The order puts the extra attack
/// first, then the damage and critical modes.
const ATTACK_MODE_ORDER: [AttackMode; 6] = [
    AttackMode::RapidShot,
    AttackMode::Flurry,
    AttackMode::PowerBlast,
    AttackMode::PowerAttack,
    AttackMode::SniperShot,
    AttackMode::CriticalStrike,
];

/// What the bot has seen of one door's fail-to-open script.
///
/// The content gates many doors behind a script that tests the world (a kill
/// counter, a level, a conversation step) and changes it as a side effect, so
/// one click is rarely the last. The bot clicks again when the world changed
/// since the last click or the script ran a different number of instructions,
/// with a back-off that grows with the clicks and a hard cap.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct HookWatch {
    clicks: u32,
    last_click_tick: u64,
    epoch_at_click: u64,
    last_instructions: Option<u64>,
    instructions_changed: bool,
    issued_tick: Option<u64>,
    /// `talk_epoch` at the last click.
    talk_at_click: u64,
    /// The epochs when the bot last sent a click (it may never have arrived):
    /// an attempt that brought no news is not repeated until something changes.
    epoch_at_issue: u64,
    talk_at_issue: u64,
    /// Clicks in a row that brought nothing new: the same instruction count
    /// and no change of the world but conversations.
    stale_clicks: u32,
}

/// Stale clicks after which a watched door is left alone until the world
/// changes. Three covers a door whose script plays a conversation at each of
/// its first steps; a door that answers the same bark every time is retired
/// after as many.
const MAX_STALE_CLICKS: u32 = 3;
/// Leader changes per locked target and module to retry it by a plain
/// interaction (a party of three has two others to try; policy v17).
const MAX_LEADER_SWITCHES: u32 = 4;
/// (route-v79) How often a member is handed the lead for one lock's Security
/// within [`LOCK_RETRY_TICKS`].
const MAX_LOCK_HANDOVERS: u32 = 3;

/// Ticks the leader's affordance answer is used again (policy v19): at walking
/// speed that is well under two metres, and nothing that can change an answer
/// has been seen ([`RoutePolicy::affordances_still_good`]).
const AFFORDANCE_REUSE_TICKS: u64 = 12;
/// With the party fighting or a living hostile within [`AFFORDANCE_HOSTILE_MM`]
/// of the leader, a shorter time: a blow does not change an answer, and a death
/// or a new enemy seen ends it anyway.
const AFFORDANCE_FIGHT_TICKS: u64 = 3;
const AFFORDANCE_HOSTILE_MM: u64 = 25_000;

/// The leader's last affordance answer, and what the world looked like then.
#[derive(Debug, Clone)]
struct AffordanceAnswer {
    tick: u64,
    leader: EntityId,
    sig: ProgressSignature,
    /// A living hostile stands within [`AFFORDANCE_HOSTILE_MM`].
    hostile_near: bool,
    /// An event that may change an answer has arrived since.
    dirty: bool,
    answer: Arc<Vec<Affordance>>,
}

#[derive(Debug, Default, Clone)]
struct LockTracking {
    normal_interacted: BTreeSet<EntityId>,
    security_attempts: BTreeMap<EntityId, u32>,
    /// (route-v50) Bash orders given on this object. A bash is cut short by
    /// a line or a fight; it is given again up to [`MAX_BASH_ATTEMPTS`].
    bash_attempts: u32,
    /// Whether a companion's Security option says untrained, as read while
    /// this record stands (the answer is asked for only when it decides
    /// something; policy v19).
    member_untrained: BTreeMap<EntityId, bool>,
}

/// Security tries of one member at one lock.
const SECURITY_TRIES: u32 = 3;
/// (route-v86) The same when a higher roll would have opened it. Security is a
/// d20 in a fight and a sure 20 outside one: KotOR II's T3-M4 failed three
/// rolls that needed a 15, with a mining droid behind the door, and never
/// tried again.
const SECURITY_TRIES_WITHIN_SKILL: u32 = 20;

/// (route-v85) A door cutter taken in hand.
#[derive(Debug, Clone, Copy)]
struct Cutting {
    who: EntityId,
    door: EntityId,
    cutter: ItemId,
    back: Option<ItemId>,
    since: u64,
}

/// State tracking an active in-flight intent.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveIntent {
    target: EntityId,
    command_name: String,
    ticks: u32,
}

struct LockEvaluationContext<'a> {
    leader: EntityId,
    target: EntityId,
    affordances: &'a [&'a Affordance],
    member_statuses: &'a BTreeMap<EntityId, &'a CharacterStatusView>,
    member_affordances: &'a BTreeMap<EntityId, Vec<&'a Affordance>>,
}

/// Deterministic bot policy for Endar Spire.
#[derive(Debug)]
pub struct RoutePolicy {
    pub destination_module: String,
    current_module: String,
    destination_distances: BTreeMap<NodeId, u32>,
    /// Module changes still to cross, per module resref (see
    /// [`compute_module_hops`]).
    module_hops: BTreeMap<String, u32>,
    binder: EntityBinder,
    active_intent: Option<ActiveIntent>,
    /// (route-v50) The tick of the last Bash order: for [`BASH_FOCUS_TICKS`]
    /// after it, a hostile out of sight is not pursued (bashing puts the
    /// leader in combat, and a light foe behind the very door was chased
    /// instead, KotOR II's medical bay).
    last_bash_tick: Option<u64>,
    /// (route-v81) Hits in a row of a leader on a locked object that took
    /// nothing off it, by leader and object. Starts again at a hit that does
    /// and when the leader takes up another weapon.
    blunt_hits: BTreeMap<(EntityId, EntityId), u32>,
    /// (route-v168) What each foe took off the party in this module.
    foe_dealt: BTreeMap<EntityId, i64>,
    /// (route-v85) The plan's door cutters (`@cutter`).
    cutter_tags: BTreeSet<String>,
    /// (route-v85) The plan's door cutter in the pack, read at each decision.
    cutter: Option<ItemId>,
    /// (route-v85) The cutter taken in hand: who, for which door, the cutter,
    /// the weapon it replaced and the tick.
    cutting: Option<Cutting>,
    /// (route-v85) How often a member took the cutter to a door.
    cutter_tries: BTreeMap<(EntityId, EntityId), u32>,
    /// (route-v86) Member and lock where a Security check failed that a 20
    /// would have passed.
    locks_within_skill: BTreeSet<(EntityId, EntityId)>,
    /// (route-v82) The mines of the module the party has found.
    mines: mines::Mines,
    /// (route-v50) A bash was ordered within [`BASH_FOCUS_TICKS`]: set at the
    /// start of each decision.
    bash_focus: bool,
    /// (route-v50) The globals some conversation condition reads (computed
    /// once from the content graph).
    gate_globals: Option<BTreeSet<cotoroid_content::plot::NodeId>>,
    /// (route-v50) The globals of [`Self::gate_globals`] a chosen reply has
    /// written, each counted once: their number is part of the progress
    /// mark, so an object already talked to is looked at again (a security
    /// terminal gives the code an office computer opens on, KotOR II's
    /// Peragus) without a reply that writes the same global every time
    /// starting the look again over and over.
    gate_writes: BTreeSet<cotoroid_content::plot::NodeId>,
    /// The nearest the leader has come to the active intent's target, in
    /// mm (policy v35): an approach that keeps getting closer is not given
    /// up, however far the target is.
    intent_closest: Option<(EntityId, i64)>,
    attempts_per_signature: BTreeMap<(ProgressSignature, String), u32>,
    lock_states: BTreeMap<(ProgressSignature, EntityId), LockTracking>,
    visited_triggers: BTreeSet<EntityId>,
    visited_interacts: BTreeSet<EntityId>,
    /// Bodies the policy sent an `Interact` to, with the number of tries
    /// (policy v10): the next decision beside one takes everything, and a
    /// body not reached after [`BODY_TRIES`] is left.
    opened_bodies: BTreeMap<EntityId, u32>,
    /// The body the last `TakeAll` went to.
    pending_take: Option<EntityId>,
    /// (route-v159) The container whose screen is still open after a take: it
    /// is closed next, as a player's screen does, so that its `OnClosed` runs.
    close_due: Option<EntityId>,
    /// (route-v160) The skill the conversation of a placeable checks, read
    /// from the plot once a module.
    console_skills: BTreeMap<EntityId, Option<i32>>,
    /// (route-v160) The members who took the lead for a placeable's skill
    /// checks, each once a module.
    console_leads: BTreeSet<(EntityId, EntityId)>,
    /// Bodies a `TakeAll` was refused as not open (the order to open them
    /// had not finished): the tick before which they are left alone and the
    /// number of refusals. A body is taken from again after the wait, up to
    /// [`MAX_TAKE_REFUSALS`] times (policy v12; before, a refused body was
    /// never tried again).
    take_refused: BTreeMap<EntityId, (u64, u32)>,
    visited_talks: BTreeSet<(ProgressSignature, EntityId)>,
    unreachable_targets: BTreeSet<(ProgressSignature, EntityId)>,
    /// (route-v50) Targets the core refused for want of a path
    /// (`InteractionFailure::Unreachable`) in a world state: closed doors
    /// among them are left until the world changes. Not a locked door's
    /// refusal, which the lock rules handle.
    pathless_targets: BTreeSet<(ProgressSignature, EntityId)>,
    /// (route-v113) How often the leader found no way to a target of this
    /// module, whatever the world state was: a container is given up at
    /// [`PATHLESS_TRIES`].
    pathless_tries: BTreeMap<EntityId, u32>,
    /// (route-v51) Creature templates that burst, with their reach in mm
    /// (`PlotGraph::bursting_templates`), read once per run.
    bursting: Option<BTreeMap<String, u32>>,
    /// (route-v51) Whether the attacker's attack on a target is ranged, from
    /// the core's attack preview: asked for bursting hostiles only.
    ranged_attack: BTreeMap<(EntityId, EntityId), bool>,
    /// (route-v57) Whether a weapon attacks at range, learned from the core's
    /// attack preview with the weapon in hand (the protocol's items carry no
    /// such flag).
    ranged_items: BTreeMap<ItemId, bool>,
    /// (route-v57) The preview asked to learn whether the weapon in hand is
    /// ranged: attacker, target and weapon.
    ranged_probe: Option<(EntityId, EntityId, ItemId)>,
    /// (route-v57) A ranged weapon wielded to shoot creatures that burst: the
    /// actor, the weapon and the weapon it replaced. The gear rules leave
    /// the actor's main hand alone until no such creature is near.
    ranged_swap: Option<(EntityId, ItemId, Option<ItemId>)>,
    /// (route-v57) Attack orders given per bursting creature; past
    /// [`SHOOT_GIVE_UP`] the creature is left to the other rules.
    shoot_orders: BTreeMap<EntityId, u32>,
    /// (route-v57) The weapon last ordered into the main hand to shoot, and
    /// when.
    shoot_equip_at: Option<(ItemId, u64)>,
    /// (route-v98) Walks to a door a script called off: the world epoch and
    /// the count.
    door_cuts: BTreeMap<EntityId, (u64, u32)>,
    /// (route-v186) A door of the plan whose walk leads out of the module by a
    /// way that is not wanted: the walk is stopped.
    door_walk_leaves: Option<EntityId>,
    /// (route-v58) Doors clicked before more looting, per world state.
    loot_doors_tried: BTreeSet<(ProgressSignature, EntityId)>,
    /// (route-v58) World states in which the leader completed an interaction:
    /// in one, a container out of reach is not taken for a shut-in leader.
    reached_states: BTreeSet<ProgressSignature>,
    /// (route-v51) When the last step away from a bursting creature was
    /// ordered.
    burst_step_at: Option<u64>,
    /// (route-v51) The leader's worn items this tick, by slot.
    leader_worn_items: BTreeMap<u8, ItemId>,
    /// (route-v51) When the leader last used a worn item's power on a foe.
    item_power_at: Option<u64>,
    /// (route-v72) When a worn item was last used on the leader itself.
    self_power_at: Option<u64>,
    /// (route-v94) What the leader's devices and grenades did to each kind of
    /// foe.
    foe_notes: item_powers::FoeNotes,
    /// (route-v88) When the leader last took a pack item of a tag in a fight
    /// alone.
    stims_at: BTreeMap<String, u64>,
    /// (route-v91) When the leader's next feat attack was last ordered.
    mode_ordered_at: Option<u64>,
    journal_entries: BTreeMap<String, i32>,
    dialogue_resrefs: BTreeMap<ConversationId, String>,
    /// (route-v38) The entry of each dialogue node entered in the
    /// conversations under way, for replies the core takes by itself.
    node_entries: BTreeMap<cotoroid_protocol::DialogueNodeId, u32>,
    dialogue_reply_attempts: BTreeMap<(String, u32), u32>,
    cached_item_options: BTreeMap<ItemId, ItemOptionsView>,
    last_healed_tick: Option<u64>,
    /// (route-v115) The tick at which the leader is hurt enough to heal and
    /// waits for the round's item: nothing else may take that item.
    heal_waits_at: Option<u64>,
    /// Tick of the last item the leader used (an `ItemUsed` event).
    last_item_used_tick: Option<u64>,
    /// Counts the changes of the world a closed door might wait on (a death,
    /// a creature made, a door opened or unlocked, a conversation, a journal
    /// or level step). Read by the retry rules, never saved.
    world_epoch: u64,
    /// (route-v187) Placeables the party is opening to use: the core holds the
    /// use while the lid opens, so the world counts as changed when the use
    /// completes, not when the lid moves.
    opening_to_use: BTreeSet<EntityId>,
    /// Conversations started or ended (a door's own reply counts here, not in
    /// `world_epoch`).
    talk_epoch: u64,
    hook_watch: BTreeMap<EntityId, HookWatch>,
    /// Doors seen open at least once.
    opened_doors: BTreeSet<EntityId>,
    /// The actor the last `DefaultLevelUpChoices` query was for (the answer
    /// carries no actor, and the runner drops the earlier results).
    level_query_actor: Option<EntityId>,
    level_up_attempts: BTreeMap<EntityId, u32>,
    /// Hostiles an approach failed on, with the epoch of the failure.
    blocked_hostiles: BTreeMap<EntityId, (u64, u64)>,
    /// Tick and conversation of the last events processed (the runner offers
    /// the same events again in each query round).
    last_observed_tick: Option<u64>,
    /// (route-v150) The base items of body gear that bars the player's own
    /// powers (`ForbiddenEquipment`), as seen while wearing them; the player,
    /// once such a bar was seen; what the leader wears on the body.
    power_bars: BTreeSet<i32>,
    barred: Option<EntityId>,
    leader_body: Option<i32>,
    /// (route-v182) When a leader who knows powers last changed its body gear.
    body_changed_at: Option<u64>,
    /// Items already tried in a slot (a refused equip is not repeated).
    equip_tried: BTreeSet<(EntityId, ItemId, u8)>,
    /// Pack weapons already compared with the one in hand.
    weapon_checked: BTreeSet<(EntityId, ItemId)>,
    /// (route-v45) The main-hand weapon (tag) each member held when its weapon
    /// comparisons were read: they are relative to it, so they are read again
    /// once it changes.
    weapon_basis: BTreeMap<EntityId, Option<String>>,
    /// (route-v190) Weapons (lowercase tag) each member put down for one the comparison
    /// rated higher, in this module. The game's comparison is not always
    /// consistent: two weapons can each rate above the other, and without
    /// this the member trades them back and forth for good.
    weapon_left: BTreeSet<(EntityId, String)>,
    /// (route-v45) The NPC row of each companion entity seen in the party table.
    npc_entities: BTreeMap<EntityId, i32>,
    /// (route-v192) Whether a companion the party may pick is not with it, from
    /// the party table last read.
    someone_away: bool,
    /// (route-v45) The most hit points seen on each companion (NPC row).
    npc_max_hp: BTreeMap<i32, i32>,
    /// (route-v45) Containers looted, by module and spot ([`SPOT_MM`] cells).
    looted_spots: BTreeSet<(String, i64, i64)>,
    /// (route-v45) The module being swept and the tick its visit began.
    sweep_start: Option<(String, u64)>,
    /// (route-v45) Tags of the items the game listed as fitting an upgrade slot.
    known_upgrades: BTreeSet<String>,
    /// (route-v158) The empty upgrade slots of the pack's gear, as the game
    /// listed them at the last store visit.
    upgrade_room: BTreeMap<ItemId, u8>,
    /// Self-use items already used before a fight.
    buffs_used: BTreeSet<ItemId>,
    /// The last conversation that offered replies: the creature talked to,
    /// the conversation resref and the content reply numbers offered.
    last_dialogue: Option<(EntityId, String, Vec<u32>)>,
    /// The tick a spoken line was first seen at, by node (policy v15).
    line_seen: BTreeMap<cotoroid_protocol::DialogueNodeId, u64>,
    /// Lines a skip was sent for.
    line_skipped: BTreeSet<cotoroid_protocol::DialogueNodeId>,
    /// Creatures whose conversation ended with replies never tried: they are
    /// talked to again, with the untried replies first.
    retalk: BTreeMap<EntityId, u32>,
    /// How often each creature was marked for another conversation.
    retalk_count: BTreeMap<EntityId, u32>,
    /// Who last damaged the leader, and when.
    attacked_by: BTreeMap<EntityId, u64>,
    /// (route-v75) Who hit a party member other than the leader, whom and at
    /// which tick; and since when the leader is on its way back to them, with
    /// the place it was last sent to.
    members_hit_by: BTreeMap<EntityId, (EntityId, u64)>,
    going_back: Option<(u64, Position)>,
    /// Ticks spent waiting for an ally to finish a fight (this module).
    ally_hold_ticks: u64,
    /// After a conversation with a creature outside the party, until when
    /// the leader gives that creature time to act before it walks into a fight.
    ally_grace_until: u64,
    /// (route-v49) The creature whose conversation started the grace.
    ally_grace_owner: Option<EntityId>,
    /// Hostile creatures seen, and the hit points they have at most (a
    /// status query, asked a tick after they were first seen).
    hostile_ids: BTreeSet<EntityId>,
    hostile_max_hp: BTreeMap<EntityId, i32>,
    /// Targets that could not be reached, with the world epoch of the failure:
    /// they are tried again once the world has changed (a door opened, a
    /// creature died).
    retry_after: BTreeMap<EntityId, u64>,
    /// Hits taken recently, per creature: (tick, damage dealt). The heal
    /// trigger follows the biggest one: a heal takes a round to start and about
    /// 90 ticks to land.
    recent_hits: BTreeMap<EntityId, Vec<(u64, i32)>>,
    /// Creatures whose damage the minimum-hit-points flag has prevented, with
    /// the tick of the last prevented hit: they cannot die while it lasts, so
    /// healing them only wastes the item.
    min_hp_guarded: BTreeMap<EntityId, u64>,
    /// Whether the leader came into this module at 1 hit point and has not
    /// been above 1 since (policy v16: the only case where the far-module hold
    /// of [`HEAL_HOLD_HOPS`] applies). `None` until the first status is read.
    entered_at_one_hp: Option<bool>,
    /// Attack modes a leader was refused (no rank, or the wrong weapon kind);
    /// forgotten when the leader changes its weapon.
    mode_unavailable: BTreeSet<(EntityId, AttackMode)>,
    /// The mode of the last `ModeAttack` sent, until the next observation
    /// shows whether it was refused.
    pending_mode: Option<(EntityId, AttackMode)>,
    /// (route-v49) What a round of each attack would deal, from the core's
    /// attack previews: (attacker, target, mode) to the expected damage of
    /// a round in hundredths. A mode is used only when it pays.
    mode_previews: BTreeMap<(EntityId, EntityId, Option<AttackMode>), i64>,
    /// Act on the effectiveness hints (policy option, default off): swap to a
    /// better weapon or turn to another hostile when the attack is judged
    /// wasted. Off, the hints are only recorded as decision reasons.
    act_on_hints: bool,
    /// Weapons an `Equip` in combat was refused for, per leader; never
    /// retried.
    equip_refused: BTreeSet<(EntityId, ItemId)>,
    /// The weapon of the last hint `Equip` sent, until the next observation
    /// shows whether it was refused.
    pending_hint_equip: Option<(EntityId, ItemId)>,
    /// Pack armour already compared with the body armour worn.
    armor_checked: BTreeSet<(EntityId, ItemId)>,
    /// The items the scripts of the current module read from an equipment
    /// slot, `(lowercase tag, slot)`, from the plot graph (policy v12).
    worn_tests: Vec<(String, u8)>,
    /// The tags of the items that the scripts of the modules on the way to the
    /// destination read from a slot (policy v13), and, for the current
    /// module, the objects that carry each of them: the creatures to talk to
    /// or fight and the containers to open to get it.
    route_items: BTreeSet<String>,
    /// (route-v31) Item tags the plan never sells (`@nosell`, `@buy`).
    unsold_items: BTreeSet<String>,
    /// Placed objects of the current module whose conversation can open a
    /// store, from the plot graph (policy v15).
    store_openers: Vec<NodeId>,
    /// (route-v166) The content has recipes ([`PlotGraph::crafts`]).
    crafts: bool,
    /// The party's credits, from the last query answer or store event.
    credits: Option<u32>,
    /// Healing units in the pack at the last inventory answer.
    heal_units: u32,
    /// The store that is open, with what it stocks.
    open_store: Option<OpenShop>,
    /// Stock items whose options were asked for.
    stock_probed: BTreeSet<ItemId>,
    item_holders: BTreeMap<String, Vec<NodeId>>,
    /// Leader changes made to retry a locked target by a plain interaction,
    /// per target, whatever the world looked like at each (policy v17: the
    /// progress signature changes with the leader, so the per-signature
    /// record alone let two locked targets pass the lead back and forth for
    /// ever).
    leader_switches: BTreeMap<EntityId, u32>,
    /// (route-v39) First tick the leader was seen still acting on a locked
    /// target: an order that never ends is held for at most
    /// `LOCK_COMMIT_TICKS`, then the target is given up. (route-v71) It starts
    /// again with each order.
    lock_committed_since: BTreeMap<EntityId, u64>,
    /// (route-v39) Plain uses the explorer ordered per placeable in this
    /// module: a panel whose use changes the world (a puzzle of toggling
    /// panels) reset the per-signature count and was used every tick.
    placeable_uses: BTreeMap<EntityId, u32>,
    /// (route-v69) How many placeables in a row the party found out of
    /// reach, with nothing reached between.
    loot_misses: u32,
    /// (route-v69) What the leader last finished using in this module.
    last_completed: Option<EntityId>,
    /// Module to the modules its doors lead to, from the plot graph.
    module_links: BTreeMap<String, BTreeSet<String>>,
    /// Modules where a conversation can open a store (read once).
    store_module_set: Option<BTreeSet<String>>,
    /// The healers of this module (route-v26).
    healers: Vec<NodeId>,
    /// (route-v46) The creatures of this module whose conversation can end in
    /// a fight, from the plot graph.
    fight_openers: Vec<NodeId>,
    /// (route-v46) Creatures whose conversation can end in a fight and whose
    /// hit points are asked for before a talk.
    talk_hp_wanted: BTreeSet<EntityId>,
    /// (route-v46) The most hit points seen on such a creature.
    talk_npc_hp: BTreeMap<EntityId, i32>,
    /// The modules that hold a healer, read once.
    healer_module_set: Option<BTreeSet<String>>,
    /// Visits to a healer since it last healed the party.
    healer_failed: BTreeMap<EntityId, u32>,
    /// The healer the leader went to, until the party is whole again.
    healer_visit: Option<EntityId>,
    /// A heal from a conversation partner landed since the last visit began.
    healed_in_talk: bool,
    /// A door toward a healer was taken since this module was entered.
    healer_trip_taken: bool,
    /// The party's gear may have changed since the gear rules last found
    /// nothing to do: the followers' packs and worn gear are read (route-v26).
    gear_dirty: bool,
    /// The tick the followers' gear was asked for.
    gear_read_tick: Option<u64>,
    /// The party size when the gear was last looked at.
    gear_party_size: usize,
    /// Trips toward a healer made in the run.
    healer_trips: u32,
    /// Modules with a healer where none could be talked to.
    healer_modules_spent: BTreeSet<String>,
    // route-v45 upgrades
    upgrades: upgrade::UpgradeState,
    /// Module changes made while a trip to a carrier or a store was on.
    seek_changes: u32,
    /// (route-v29) The explorer's last interacted candidate (object, node
    /// name), and the `obj:` candidates that turned out to change the module:
    /// exits the plot graph does not mark as transitions (a lift door).
    last_candidate: Option<(EntityId, String)>,
    /// (route-v61) Routes that failed since the plot last moved, left out of
    /// the destination distances.
    dead_routes: BTreeSet<NodeId>,
    /// (route-v65) Ways into a module that proved a dead end (left again the
    /// way it came, with the journal and party as they were): failed routes
    /// until the journal or the party changes (what the bot's own replies
    /// write does not bring them back).
    pocket_routes: BTreeSet<NodeId>,
    /// (route-v65) A conversation whose line toward the destination was
    /// withheld behind a skill check: its owner and the skills (rows of
    /// `skills.2da`). It is talked to again by the member with most ranks.
    skill_talk: Option<(EntityId, BTreeSet<i32>)>,
    /// (route-v67) The object whose use script the leader last set off, and
    /// when.
    used_at: Option<(EntityId, u64)>,
    /// (route-v66) The bark being spoken.
    bark: Option<ConversationId>,
    /// (route-v82) The order a conversation came between: it is the bot's
    /// intent again when the leader is still carrying it out afterwards.
    talked_over: Option<ActiveIntent>,
    /// (route-v66) The owner such a talk was ordered with, and the ticks since
    /// the walk there ended: the conversation opens a tick or two after, and
    /// no other rule may take the lead away before.
    skill_talk_sent: Option<(EntityId, u32)>,
    /// (route-v65) The members made leader to talk to each owner that way.
    skill_talk_tried: BTreeSet<(EntityId, EntityId)>,
    /// (route-v65) The journal and party when the pockets were last kept.
    pocket_mark: String,
    /// (route-v61) The plot mark the dead routes belong to.
    dead_mark: String,
    /// (route-v61) The dead routes changed: the distances are computed again.
    dead_dirty: bool,
    /// (route-v61) Orders given this visit per transition node.
    transition_orders: BTreeMap<NodeId, u32>,
    /// (route-v62) The globals the conditions of withheld replies toward the
    /// destination read, since the plot last moved: the chain's seeds.
    chain_seeds: BTreeSet<NodeId>,
    /// (route-v63) The withheld replies the seeds come from, with their
    /// entries: kept until the reply is offered, whatever else moves.
    chain_withheld: BTreeMap<NodeId, NodeId>,
    /// (route-v63) Ways into a module from which a chain site there could
    /// not be reached: left out of the distances until the chain is done.
    blocked_arrivals: BTreeSet<NodeId>,
    /// (route-v64) Chain sites the leader used or could not reach.
    chain_tried: BTreeSet<NodeId>,
    /// (route-v64) Withheld replies whose chain was tried to the end without
    /// the reply being offered: they seed it no more.
    chain_spent: BTreeSet<NodeId>,
    /// (route-v62) The condition chain back from [`Self::chain_seeds`].
    chain: cotoroid_content::plot::ConditionChain,
    /// (route-v62) The seeds [`Self::chain`] was computed for.
    chain_for: BTreeSet<NodeId>,
    /// (route-v62) Chain sites still sought: goals in any module, and the
    /// distances lead to them as to the destination.
    chain_sites: BTreeSet<NodeId>,
    /// (route-v63) Chain sites found unreachable since the plot last moved:
    /// still sought (from another side), not counted as used.
    chain_unreached: BTreeSet<NodeId>,
    /// (route-v63) The transition last ordered, and the one the leader
    /// arrived in this module by.
    last_transition: Option<NodeId>,
    arrival_transition: Option<NodeId>,
    /// (route-v80) How often the leader went to another module by each
    /// transition.
    ways_taken: BTreeMap<NodeId, u32>,
    /// (route-v66) This module still has a way toward the destination, other
    /// than back where the leader came from, that was not tried.
    onward_untried: bool,
    /// (route-v65) The plot mark when the leader came into this module.
    arrival_plot: Option<String>,
    obj_exits: BTreeSet<String>,
    /// (route-v29) The leader's interactions that failed as unreachable in a
    /// row, and the leader they were counted for.
    leader_unreachable: (Option<EntityId>, u32),
    /// (route-v30) Where the leader stood at the first of those failures: a
    /// leader that walked on since is not stuck.
    leader_fail_from: Option<cotoroid_protocol::Position>,
    /// (route-v30) Members that handed the lead back as stuck: the lock rules
    /// do not make them leader again in this module.
    /// Where each stood; (route-v191) one that has walked away from there is
    /// no longer stuck.
    stuck_members: BTreeMap<EntityId, cotoroid_protocol::Position>,
    /// Whether the last graph evaluation sent the leader to another module.
    seek_active: bool,
    /// Tags of what the leader holds (pack and worn), from the last
    /// inventory and equipment answers.
    held_tags: BTreeSet<String>,
    /// `(item, slot)` already tried for a tested slot in this module.
    wear_tried: BTreeSet<(ItemId, u8)>,
    /// How often the run has changed the world: deaths, item moves and
    /// experience gains seen so far (policy v12).
    change_counts: [u32; 3],
    /// (route-v43) The last stall mark, the tick it last changed and the tick
    /// it was last read.
    stall_mark: Option<String>,
    stall_since: u64,
    stall_checked: Option<u64>,
    /// The module a transition node leads to, from the plot graph.
    transition_targets: BTreeMap<NodeId, String>,
    /// The module the bot came from (policy v14).
    previous_module: String,
    /// The progress mark when the current module was entered.
    entered_mark: Option<String>,
    /// Per module: the mark at which a visit that changed nothing ended. A
    /// door into that module has no priority while the mark is the same.
    idle_visit_marks: BTreeMap<String, String>,
    /// (route-v51) How often each module was entered with the same plot
    /// mark ([`RoutePolicy::plot_mark`]): a door into a module entered
    /// [`LOOP_ENTRIES`] times with no plot change between goes behind every
    /// other goal, so a ping-pong between two modules gives way to an untried
    /// object (fights and loot do not count as progress here).
    loop_entries: BTreeMap<(String, String), u32>,
    /// (route-v51) The locked targets of this module whose every way open is
    /// spent.
    spent_locks: BTreeSet<EntityId>,
    /// (route-v52) Placeables the leader could not reach, by the doors open
    /// when it tried: the loot rule leaves them until a door opens or the
    /// module changes (the look-again reset of other memories does not bring
    /// them back: foes that respawn made it loop).
    unreached_placeables: BTreeSet<(BTreeSet<EntityId>, EntityId)>,
    /// (route-v52) Walks into each transition trigger in this visit: at most
    /// [`TRIGGER_WALKS`] (a walk a bark or a door cut short is tried again).
    walked_triggers: BTreeMap<EntityId, u32>,
    /// (route-v84) The doors whose opening in this visit has brought the exits
    /// given up back.
    doors_renewed: BTreeSet<EntityId>,
    /// (route-v85) Shut doors clicked before going back the way the party came,
    /// on this visit.
    doors_before_back: BTreeSet<EntityId>,
    /// (route-v85) The explore walk under way (by its first tick), the tick of
    /// its last order and where the leader stood then.
    walk_order: Option<(u64, u64, Position)>,
    /// (route-v52) The explore walk under way leads into a transition
    /// trigger: it holds like an in-flight interaction.
    transition_walk: bool,
    /// (route-v76) The trigger and the route of that walk while it counts as a
    /// try: a fight that cuts it short takes the try back.
    walk_try: Option<(EntityId, NodeId)>,
    /// (route-v85) The walks to each trigger a conversation cut short in this
    /// visit.
    talk_cuts: BTreeMap<EntityId, u32>,
    /// (route-v77) The plot triggers walked into this run, with the plot mark
    /// at the time: not again on a later visit while nothing has changed (one
    /// beside a way out took the leader out and back five times).
    plot_walks: BTreeMap<NodeId, String>,
    /// (route-v77) When the main character last took the lead for a fight.
    fight_lead_at: Option<u64>,
    /// (route-v132) When a companion about to give the lead up was last sent
    /// at a foe in place of its walk.
    fight_walk_cut_at: Option<u64>,
    /// (route-v145) What each party member in view wears, by slot.
    worn_now: BTreeMap<EntityId, BTreeMap<u8, String>>,
    /// (route-v145) Since when a script has kept the screen black.
    black_since: Option<u64>,
    /// (route-v77) The plot triggers that took the leader out of their module
    /// (a way out overlaps them): not walked into for the plot again.
    plot_exits: BTreeSet<NodeId>,
    /// (route-v77) The plot trigger last walked into, and when.
    last_plot_walk: Option<(NodeId, u64)>,
    /// (route-v77) When each leader last tried a locked object plainly: a
    /// failed try whose script spawns something is progress of a kind, and it
    /// was tried again every tick.
    lock_tries: BTreeMap<(EntityId, EntityId), u64>,
    /// (route-v83) How many of those tries were called off on the way.
    lock_tries_called_off: BTreeMap<(EntityId, EntityId), u32>,
    /// (route-v79) When a member was first handed the lead for a lock's
    /// Security (by member and target), and how often since.
    lock_handovers: BTreeMap<(EntityId, EntityId), (u64, u32)>,
    /// (route-v52) Move orders given again in the transition walk under way.
    walk_reissues: u32,
    /// (route-v52) The last tick a party member was hurt by something that
    /// is not a creature.
    hurt_by_world_at: Option<u64>,
    /// (route-v51) The objects of this module that open each of its doors by
    /// script ([`PlotGraph::door_openers`]): while such a door is locked and
    /// spent, its openers are goals as near as a wanted key.
    door_openers: BTreeMap<NodeId, BTreeSet<NodeId>>,
    /// The module each door of the current module leads to (built on first
    /// use after a module change).
    door_targets: Option<BTreeMap<EntityId, String>>,
    /// Grenades thrown at a group, per throw tick (a throw takes a round).
    last_grenade_tick: Option<u64>,
    /// The poison effects on each creature seen (route-v22), by effect id.
    poisoned: BTreeMap<EntityId, BTreeSet<u64>>,
    /// (route-v101) Creatures seen healing another creature outside the party.
    menders: BTreeSet<EntityId>,
    /// The tick a cure was last given to each creature.
    last_cure: BTreeMap<EntityId, u64>,
    /// Pack items whose options were asked for by the grenade rule (once each,
    /// whatever the answer).
    options_asked: BTreeSet<ItemId>,
    /// The leader's last affordance answer (policy v19).
    affordance_answer: Option<AffordanceAnswer>,
    /// The tick whose first query round left the leader's affordances out.
    affordances_reused_at: Option<u64>,
    /// The tick the lock rule asked for the companions' affordances.
    members_asked_at: Option<u64>,
    /// Per item the route's scripts read from a slot, the modules that hold it
    /// (policy v19).
    item_modules: BTreeMap<String, BTreeSet<String>>,
    /// Tags the leader has held at some time in this run.
    ever_held: BTreeSet<String>,
    /// Visits made to a module while an item it holds was wanted.
    item_visits: BTreeMap<(String, String), u32>,
    /// Module links whose door was tried and stayed shut, with the world epoch.
    shut_links: BTreeMap<(String, String), u64>,
    /// How the player's levels are spent (policy v19).
    build: BuildPlan,
    /// (route-v21) The goal plan of a whole-campaign run, if any.
    goals: Option<goals::GoalState>,
    /// (route-v21) `SetPartyTactics` Smart was sent.
    tactics_asked: bool,
    /// (route-v21) When `PazaakQuit` was last sent.
    pazaak_quit_at: Option<u64>,
    /// (route-v37) The last input the minigame policy sent.
    minigame_memory: cotoroid_core::minigame::play::policy::PolicyMemory,
    /// (route-v37) The open race's scene was read.
    minigame_scene_read: bool,
    /// (route-v37) Store visits that found nothing to sell toward the
    /// plan's `@credits` target, and the target they were for.
    credit_dry_visits: (u32, u32),
    /// (route-v39) Store visits that ended with nothing more to buy while
    /// healing was still wanted, and the healing units and credits they saw:
    /// a store that sells nothing the bot counts as healing drew it back for
    /// good.
    heal_dry_visits: (u32, u32, u32),
    /// (route-v38) The objects scripts created in this module since entry:
    /// the module view holds only what the area file placed.
    spawned: Vec<cotoroid_protocol::EntityDescriptor>,
    /// (route-v134) The bags creatures left when their bodies went, and the
    /// tag of the creature each came from.
    creature_bags: BTreeMap<EntityId, String>,
    /// (route-v38) The last healing order (member, item tag), and the
    /// pairs a refusal ruled out (a medpac on a droid leader).
    heal_order: Option<(EntityId, String)>,
    heal_refused: BTreeSet<(EntityId, String)>,
    /// The player the last level-up options query was for.
    level_options_actor: Option<EntityId>,
    /// The player's pending levels are held until this tick, when the options
    /// are read again.
    level_hold_until: u64,
    /// The consoles of this module that open the galaxy map (policy v19).
    galaxy_consoles: Vec<NodeId>,
    /// The map has been answered: the planet picked, or the map closed.
    galaxy_answered: bool,
    console_tries: u32,
    /// (route-v104) The console last clicked, and how many clicks on this
    /// visit a scene called off.
    console_cuts: (Option<EntityId>, u32),
    /// Orders to walk onto the way off a ship, and the tick of the last.
    leave_orders: u32,
    last_leave_order: Option<u64>,
    /// The run started from a save: it is mid-game from its first tick.
    mid_game: bool,
    /// The transitions and the distances to the destination were read.
    graph_read: bool,
    /// The placed objects of the current module in the plot graph, read once
    /// per module (the graph holds every module of the game).
    module_nodes: Vec<NodeId>,
    /// Force powers and rest (policy v20).
    powers: powers::PowerMemory,
    /// When the next free item is allowed, per actor (policy v20).
    free_item_next: BTreeMap<EntityId, u64>,
    /// A member was hurt at the last reading: the followers' packs are read too.
    party_hurt: bool,
    /// Healing units in the followers' packs at the last reading.
    member_heal_units: u32,
    /// Replies chosen in the conversation under way, for loops (policy v20).
    talk_replies: BTreeMap<u32, u32>,
    /// (route-v188) The menus the conversation under way has shown: by entry,
    /// the replies offered that lead on.
    talk_menus: BTreeMap<u32, BTreeSet<u32>>,
    talk_conversation: Option<ConversationId>,
    /// (route-v54) The plot mark when the present conversation began: a
    /// conversation that moved the plot on (a journal entry, a gate global)
    /// is held again with the same speaker, whose next lines may go on.
    talk_start_plot: Option<String>,
    /// (route-v54) A reply of the present conversation wrote a global some
    /// conversation opens on.
    talk_wrote_gate: bool,
    /// (route-v54) How often a step away from a bursting creature cut short
    /// the walk to each target this visit.
    burst_interrupts: BTreeMap<EntityId, u32>,
    /// (route-v55) The gate writers of each door opener (graph, cached).
    gate_writer_cache: BTreeMap<NodeId, BTreeSet<NodeId>>,
    /// (route-v55) Objects, in any module, that write what a used opener of a
    /// door still shut checks for: goals until used.
    pending_gate_writers: BTreeSet<NodeId>,
    /// (route-v55) Gate writers used, by plot mark: not sought again until
    /// the plot moves.
    gate_writers_done: BTreeSet<(NodeId, String)>,
    /// (route-v70) The writers sought that the leader was sent to use in this
    /// module. A terminal that takes the party away is used although the bot
    /// never stands beside it afterwards.
    writers_ordered: BTreeSet<NodeId>,
    /// (route-v55) The modules of [`Self::pending_gate_writers`].
    gate_writer_module_set: BTreeSet<String>,
    /// (route-v56) The triggers of this module that hurt: never explored.
    hazard_triggers: BTreeSet<EntityId>,
    /// (route-v64) The plot triggers of this module (graph): walked into.
    plot_triggers: BTreeSet<NodeId>,
    /// (route-v68) The triggers of this module whose scripts start another
    /// module (graph), and the entities they are.
    exit_triggers: BTreeSet<NodeId>,
    exit_trigger_ents: BTreeSet<EntityId>,
    talk_aborted: bool,
    /// The trigger the leader is walking to: where, and the tick of the order
    /// (policy v20; before, the next trigger's order replaced it a tick later
    /// and no trigger was reached this way).
    explore_walk: Option<(Position, u64)>,
    /// The progress mark at which this module's goals were last looked at again.
    look_again_mark: Option<String>,
    /// Creatures talked to, by module and place in the area's list, with the
    /// progress mark at the time: a creature whose last conversation left the
    /// world as it is now is not talked to again (policy v20; entity ids
    /// restart with each module, the place in the list does not).
    talk_marks: BTreeMap<(String, u32), String>,
    /// Item options read for one party member: legality and the game's
    /// comparison depend on who wears the item (route-v26).
    gear_options: BTreeMap<(EntityId, ItemId), ItemOptionsView>,
    /// The member an item-options query was asked for, until it is answered
    /// (the answer does not name the actor).
    gear_pending: BTreeMap<ItemId, EntityId>,
    /// Member and item pairs whose options were asked for.
    gear_asked: BTreeSet<(EntityId, ItemId)>,
    /// Equips tried per member, item and slot by the empty-slot rules.
    gear_attempts: BTreeMap<(EntityId, ItemId, u8), u32>,
}

/// What one tick's queries say, read once and shared by the rules.
struct Frame<'a> {
    obs: &'a Observation<'a>,
    leader: EntityId,
    sig: ProgressSignature,
    leader_status: Option<&'a CharacterStatusView>,
    leader_affordances: Vec<&'a Affordance>,
    member_affordances: BTreeMap<EntityId, Vec<&'a Affordance>>,
    member_statuses: BTreeMap<EntityId, &'a CharacterStatusView>,
    inventory_items: Vec<&'a ItemView>,
    /// The followers' packs, when they were read (the leader can use them).
    member_pack_items: Vec<&'a ItemView>,
    leader_equipped_tags: BTreeMap<u8, String>,
    /// The leader's worn items are known and no weapon is among them.
    leader_bare: bool,
    /// What each party member wears, by slot, as the tag (route-v26). A
    /// member whose equipment was not read is absent.
    member_equipped: BTreeMap<EntityId, BTreeMap<u8, String>>,
    /// Every pack item of the party (the pack is shared), once each.
    gear_pool: Vec<&'a ItemView>,
}

impl Frame<'_> {
    /// Whether the leader is already walking to `target` to interact with it.
    fn interacting_with(&self, target: EntityId) -> bool {
        self.leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| {
                a.kind == ActionKind::Interact && a.target == Some(ActionTargetView::Entity(target))
            })
    }
}

/// (route-v75) A member under attack farther than this from the leader is
/// walked back to.
const LEFT_BEHIND_MM: i64 = 10_000;
/// (route-v75) How long the leader walks back to one fight.
const GO_BACK_TICKS: u64 = 1_800;

/// The fight as it stands this tick: who is hostile, who is engaged.
struct Fight<'a> {
    in_combat: bool,
    hostiles: Vec<&'a Affordance>,
    ally_fight: bool,
    engaged: Vec<&'a Affordance>,
    in_sight: Vec<&'a Affordance>,
    /// A hostile is still in the fight: nothing is looted.
    under_fire: bool,
}

mod bursts;
mod combat;
mod decide;
mod dialogue;
mod doors;
mod events;
mod explore;
mod goals;
mod graph;
mod heal;
mod healer;
mod hold;
mod item_powers;
mod locks;
mod loot;
mod mines;
mod powers;
mod shop;
mod travel;
mod upgrade;
mod upkeep;

pub use graph::{
    compute_destination_distances, compute_destination_distances_without, compute_module_hops,
    compute_seek_hops,
};
pub use travel::{module_area, planet_of_module, planet_to_pick, trigger_stand_point};
pub use upkeep::{granted_force_class, planned_level};

impl RoutePolicy {
    /// The policy of a run: the destination and where the run starts from.
    #[must_use]
    pub fn for_scenario(scenario: &ScenarioConfig) -> Self {
        let mut policy = Self::new(&scenario.destination_module);
        policy.mid_game = scenario.start_kind != StartKind::NewGame;
        policy.build = scenario.build.clone();
        if let Some(plan) = &scenario.goals {
            policy = policy.with_goals(plan.clone());
        }
        policy
    }

    /// Act on the attack-effectiveness hints (default off): equip a better
    /// weapon, or turn to another hostile, when an attack is judged wasted.
    #[must_use]
    pub fn with_act_on_hints(mut self, on: bool) -> Self {
        self.act_on_hints = on;
        self
    }

    /// Create a new Endar Spire policy targeting `destination_module`.
    #[must_use]
    pub fn new(destination_module: impl Into<String>) -> Self {
        Self {
            destination_module: destination_module.into(),
            current_module: String::new(),
            destination_distances: BTreeMap::new(),
            module_hops: BTreeMap::new(),
            binder: EntityBinder::new(),
            active_intent: None,
            last_bash_tick: None,
            blunt_hits: BTreeMap::new(),
            foe_dealt: BTreeMap::new(),
            cutter_tags: BTreeSet::new(),
            cutter: None,
            cutting: None,
            cutter_tries: BTreeMap::new(),
            locks_within_skill: BTreeSet::new(),
            mines: mines::Mines::default(),
            bash_focus: false,
            gate_globals: None,
            gate_writes: BTreeSet::new(),
            intent_closest: None,
            attempts_per_signature: BTreeMap::new(),
            lock_states: BTreeMap::new(),
            visited_triggers: BTreeSet::new(),
            visited_interacts: BTreeSet::new(),
            opened_bodies: BTreeMap::new(),
            pending_take: None,
            close_due: None,
            console_skills: BTreeMap::new(),
            console_leads: BTreeSet::new(),
            take_refused: BTreeMap::new(),
            visited_talks: BTreeSet::new(),
            unreachable_targets: BTreeSet::new(),
            pathless_targets: BTreeSet::new(),
            pathless_tries: BTreeMap::new(),
            bursting: None,
            ranged_attack: BTreeMap::new(),
            ranged_items: BTreeMap::new(),
            ranged_probe: None,
            ranged_swap: None,
            shoot_orders: BTreeMap::new(),
            shoot_equip_at: None,
            door_cuts: BTreeMap::new(),
            door_walk_leaves: None,
            loot_doors_tried: BTreeSet::new(),
            reached_states: BTreeSet::new(),
            burst_step_at: None,
            leader_worn_items: BTreeMap::new(),
            item_power_at: None,
            self_power_at: None,
            foe_notes: item_powers::FoeNotes::default(),
            stims_at: BTreeMap::new(),
            mode_ordered_at: None,
            journal_entries: BTreeMap::new(),
            dialogue_resrefs: BTreeMap::new(),
            node_entries: BTreeMap::new(),
            dialogue_reply_attempts: BTreeMap::new(),
            cached_item_options: BTreeMap::new(),
            last_healed_tick: None,
            heal_waits_at: None,
            last_item_used_tick: None,
            world_epoch: 0,
            opening_to_use: BTreeSet::new(),
            talk_epoch: 0,
            hook_watch: BTreeMap::new(),
            opened_doors: BTreeSet::new(),
            level_query_actor: None,
            level_up_attempts: BTreeMap::new(),
            blocked_hostiles: BTreeMap::new(),
            last_observed_tick: None,
            power_bars: BTreeSet::new(),
            barred: None,
            leader_body: None,
            body_changed_at: None,
            equip_tried: BTreeSet::new(),
            weapon_checked: BTreeSet::new(),
            weapon_basis: BTreeMap::new(),
            weapon_left: BTreeSet::new(),
            npc_entities: BTreeMap::new(),
            someone_away: false,
            npc_max_hp: BTreeMap::new(),
            looted_spots: BTreeSet::new(),
            sweep_start: None,
            known_upgrades: BTreeSet::new(),
            upgrade_room: BTreeMap::new(),
            buffs_used: BTreeSet::new(),
            last_dialogue: None,
            line_seen: BTreeMap::new(),
            line_skipped: BTreeSet::new(),
            retalk: BTreeMap::new(),
            retalk_count: BTreeMap::new(),
            attacked_by: BTreeMap::new(),
            members_hit_by: BTreeMap::new(),
            going_back: None,
            ally_hold_ticks: 0,
            ally_grace_until: 0,
            ally_grace_owner: None,
            hostile_ids: BTreeSet::new(),
            hostile_max_hp: BTreeMap::new(),
            retry_after: BTreeMap::new(),
            recent_hits: BTreeMap::new(),
            min_hp_guarded: BTreeMap::new(),
            entered_at_one_hp: None,
            mode_unavailable: BTreeSet::new(),
            pending_mode: None,
            mode_previews: BTreeMap::new(),
            act_on_hints: false,
            equip_refused: BTreeSet::new(),
            pending_hint_equip: None,
            armor_checked: BTreeSet::new(),
            worn_tests: Vec::new(),
            route_items: BTreeSet::new(),
            unsold_items: BTreeSet::new(),
            store_openers: Vec::new(),
            crafts: false,
            credits: None,
            heal_units: u32::MAX,
            open_store: None,
            stock_probed: BTreeSet::new(),
            item_holders: BTreeMap::new(),
            leader_switches: BTreeMap::new(),
            lock_committed_since: BTreeMap::new(),
            placeable_uses: BTreeMap::new(),
            loot_misses: 0,
            last_completed: None,
            module_links: BTreeMap::new(),
            store_module_set: None,
            healers: Vec::new(),
            fight_openers: Vec::new(),
            talk_hp_wanted: BTreeSet::new(),
            talk_npc_hp: BTreeMap::new(),
            healer_module_set: None,
            healer_failed: BTreeMap::new(),
            healer_visit: None,
            healed_in_talk: false,
            healer_trip_taken: false,
            healer_trips: 0,
            gear_dirty: true,
            gear_read_tick: None,
            gear_party_size: 0,
            healer_modules_spent: BTreeSet::new(),
            // route-v45 upgrades
            upgrades: upgrade::UpgradeState::default(),
            seek_changes: 0,
            last_candidate: None,
            dead_routes: BTreeSet::new(),
            pocket_routes: BTreeSet::new(),
            skill_talk: None,
            skill_talk_sent: None,
            bark: None,
            talked_over: None,
            used_at: None,
            skill_talk_tried: BTreeSet::new(),
            pocket_mark: String::new(),
            dead_mark: String::new(),
            dead_dirty: false,
            chain_seeds: BTreeSet::new(),
            chain_withheld: BTreeMap::new(),
            blocked_arrivals: BTreeSet::new(),
            chain_tried: BTreeSet::new(),
            chain_spent: BTreeSet::new(),
            chain: cotoroid_content::plot::ConditionChain::default(),
            chain_for: BTreeSet::new(),
            chain_sites: BTreeSet::new(),
            chain_unreached: BTreeSet::new(),
            last_transition: None,
            arrival_transition: None,
            ways_taken: BTreeMap::new(),
            arrival_plot: None,
            onward_untried: false,
            transition_orders: BTreeMap::new(),
            obj_exits: BTreeSet::new(),
            leader_unreachable: (None, 0),
            leader_fail_from: None,
            stuck_members: BTreeMap::new(),
            seek_active: false,
            held_tags: BTreeSet::new(),
            wear_tried: BTreeSet::new(),
            change_counts: [0; 3],
            stall_mark: None,
            stall_since: 0,
            stall_checked: None,
            transition_targets: BTreeMap::new(),
            previous_module: String::new(),
            entered_mark: None,
            idle_visit_marks: BTreeMap::new(),
            loop_entries: BTreeMap::new(),
            spent_locks: BTreeSet::new(),
            unreached_placeables: BTreeSet::new(),
            walked_triggers: BTreeMap::new(),
            doors_renewed: BTreeSet::new(),
            doors_before_back: BTreeSet::new(),
            walk_order: None,
            transition_walk: false,
            walk_try: None,
            talk_cuts: BTreeMap::new(),
            plot_walks: BTreeMap::new(),
            fight_lead_at: None,
            fight_walk_cut_at: None,
            worn_now: BTreeMap::new(),
            black_since: None,
            plot_exits: BTreeSet::new(),
            last_plot_walk: None,
            lock_tries: BTreeMap::new(),
            lock_tries_called_off: BTreeMap::new(),
            lock_handovers: BTreeMap::new(),
            walk_reissues: 0,
            hurt_by_world_at: None,
            door_openers: BTreeMap::new(),
            door_targets: None,
            last_grenade_tick: None,
            poisoned: BTreeMap::new(),
            menders: BTreeSet::new(),
            last_cure: BTreeMap::new(),
            options_asked: BTreeSet::new(),
            affordance_answer: None,
            affordances_reused_at: None,
            members_asked_at: None,
            item_modules: BTreeMap::new(),
            ever_held: BTreeSet::new(),
            item_visits: BTreeMap::new(),
            shut_links: BTreeMap::new(),
            build: BuildPlan::default(),
            goals: None,
            tactics_asked: false,
            pazaak_quit_at: None,
            minigame_memory: Default::default(),
            minigame_scene_read: false,
            credit_dry_visits: (0, 0),
            heal_dry_visits: (0, 0, 0),
            spawned: Vec::new(),
            creature_bags: BTreeMap::new(),
            heal_order: None,
            heal_refused: BTreeSet::new(),
            level_options_actor: None,
            level_hold_until: 0,
            galaxy_consoles: Vec::new(),
            galaxy_answered: false,
            console_tries: 0,
            console_cuts: (None, 0),
            leave_orders: 0,
            last_leave_order: None,
            mid_game: false,
            graph_read: false,
            module_nodes: Vec::new(),
            powers: powers::PowerMemory::default(),
            free_item_next: BTreeMap::new(),
            party_hurt: false,
            member_heal_units: 0,
            talk_replies: BTreeMap::new(),
            talk_menus: BTreeMap::new(),
            talk_conversation: None,
            talk_start_plot: None,
            talk_wrote_gate: false,
            burst_interrupts: BTreeMap::new(),
            gate_writer_cache: BTreeMap::new(),
            pending_gate_writers: BTreeSet::new(),
            gate_writers_done: BTreeSet::new(),
            writers_ordered: BTreeSet::new(),
            gate_writer_module_set: BTreeSet::new(),
            hazard_triggers: BTreeSet::new(),
            plot_triggers: BTreeSet::new(),
            exit_triggers: BTreeSet::new(),
            exit_trigger_ents: BTreeSet::new(),
            talk_aborted: false,
            explore_walk: None,
            look_again_mark: None,
            talk_marks: BTreeMap::new(),
            gear_options: BTreeMap::new(),
            gear_pending: BTreeMap::new(),
            gear_asked: BTreeSet::new(),
            gear_attempts: BTreeMap::new(),
        }
    }
}

/// A store window the bot has to deal with (policy v15).
#[derive(Debug, Clone)]
struct OpenShop {
    store: EntityId,
    sells: bool,
    stock: Vec<cotoroid_protocol::StockView>,
    /// Units bought in this window.
    bought: u32,
    /// Ticks the window has been handled.
    ticks: u32,
    /// A trade was refused: close it.
    failed: bool,
    /// The store buys from the player.
    buys: bool,
    /// What it pays for the pack, once asked for.
    offers: Vec<cotoroid_protocol::PackOffer>,
    offers_asked: bool,
    /// (route-v37) Something was sold toward a `@credits` target here.
    sold_for_credits: bool,
    /// (route-v86) Every item it offered when it opened.
    offered: BTreeSet<ItemId>,
    /// (route-v86) Members the worth of the stock was asked for.
    gear_asked: BTreeSet<EntityId>,
    /// (route-v86) The member and slot gear was bought for in this window.
    gear_bought: BTreeSet<(EntityId, u8)>,
}
