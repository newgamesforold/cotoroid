// SPDX-License-Identifier: GPL-3.0-or-later

//! The game a content profile belongs to (ADR-0064).
//!
//! Cotoroid runs one engine for two games, KotOR I and KotOR II (*The Sith
//! Lords*). The game is never a setting of its own: every [`ProfileId`]
//! belongs to exactly one game, and the game follows from the profile.
//! Saves, replays and caches already record the profile, so they record the
//! game too.
//!
//! Where the two engines differ, the difference is a field of
//! [`GameTraits`], read through [`GameId::traits`]. Engine code asks the
//! traits; it never tests the game id itself (ADR-0064 decision 3).
//!
//! [`ProfileId`]: crate::ProfileId

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::directory::DirScope;

/// Which game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameId {
    /// *Star Wars: Knights of the Old Republic*.
    K1,
    /// *Star Wars: Knights of the Old Republic II: The Sith Lords*.
    K2,
}

impl GameId {
    /// Both games, KotOR I first.
    pub const ALL: [Self; 2] = [Self::K1, Self::K2];

    /// Stable lowercase name: `k1` or `k2`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::K1 => "k1",
            Self::K2 => "k2",
        }
    }

    /// Parses a (case-insensitive) game name: `k1`, `k2`, or `tsl` for
    /// KotOR II.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "k1" | "kotor1" => Some(Self::K1),
            "k2" | "kotor2" | "tsl" => Some(Self::K2),
            _ => None,
        }
    }

    /// The game's short name for people: `KotOR I` or `KotOR II`.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::K1 => "KotOR I",
            Self::K2 => "KotOR II",
        }
    }

    /// What differs between the two engines.
    #[must_use]
    pub const fn traits(self) -> &'static GameTraits {
        match self {
            Self::K1 => &K1_TRAITS,
            Self::K2 => &K2_TRAITS,
        }
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How sure a trait is. Every trait cites where it comes from in
/// `specs/games.md`; a provisional one waits on research (rule: research
/// first) and may change without an ADR amendment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    /// The reference engines agree, or research answered it.
    Agreed,
    /// One reference, or none: held until research answers.
    Provisional,
}

/// What the engine keeps about the player's alignment for the scripts, by the
/// names the content gives them (all lowercase).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignmentStory {
    /// The global number that holds the player's alignment.
    pub value: &'static str,
    /// The global number every shift towards the light adds to.
    pub light_total: &'static str,
    /// The global number every shift towards the dark adds to.
    pub dark_total: &'static str,
    /// The script the engine runs once the player has seen the notice of a
    /// shift.
    pub notice_script: &'static str,
}

/// How far the effects on one number may move it (ADR-0026 amendment 52).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectCap {
    /// The most the increases give.
    pub bonus: i32,
    /// The most the decreases take, as a positive number.
    pub penalty: i32,
    /// Whether the increases and the decreases are each cut before they are
    /// netted, rather than their net alone.
    pub each_side: bool,
}

impl EffectCap {
    const fn net(limit: i32) -> Self {
        Self {
            bonus: limit,
            penalty: limit,
            each_side: false,
        }
    }

    const fn sides(bonus: i32, penalty: i32) -> Self {
        Self {
            bonus,
            penalty,
            each_side: true,
        }
    }
}

/// The caps on what the effects of a creature add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectCaps {
    /// Each ability score.
    pub ability: EffectCap,
    /// The attack bonus.
    pub attack: EffectCap,
    /// Each saving throw.
    pub save: EffectCap,
    /// Each skill.
    pub skill: EffectCap,
    /// The damage of a hit; `None`: no cap.
    pub damage: Option<EffectCap>,
}

/// What differs in a Pazaak match (ADR-0043 amendment 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PazaakTraits {
    /// The five special side cards exist: tiebreaker, double, the two sign
    /// turners and the variable card; a tiebreaker decides equal totals.
    pub special_cards: bool,
    /// A side that fills its table without going over 20 wins the set once
    /// both sides stand, unless the other side's table is full too.
    pub full_table_wins: bool,
    /// The player stands by itself when ahead of a standing opponent, both
    /// below 20.
    pub player_stands_when_ahead: bool,
    /// How many rows of `pazaakdecks.2da`, from the first, a negative deck
    /// selector picks from; `None`: all of them.
    pub random_deck_rows: Option<usize>,
    /// In a tutorial match, playing a hand card on a total below this asks
    /// first; `None`: never.
    pub tutorial_card_below: Option<i32>,
}

/// How `ShowTutorialWindow` finds its text in `tutorial.2da` (ADR-0029
/// amendment 26).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TutorialTraits {
    /// The script's window numbers, each with the label of the table row it
    /// shows; `None`: the number is the row itself.
    pub windows: Option<&'static [(i32, &'static str)]>,
    /// The name of the message columns before their number.
    pub message_column: &'static str,
}

/// The engine differences between the games, as data (ADR-0064 decision 3).
///
/// Only differences the engine has to know are here. Differences in content
/// (2DA columns, GFF fields, script routines) are read from the content and
/// need no trait. The register with sources is `specs/games.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameTraits {
    /// The game.
    pub game: GameId,
    /// The original executable in the game root (for setup's check).
    pub executable: &'static str,
    /// The loose voice-over folder (`streamwaves` in KotOR I, `streamvoice`
    /// in KotOR II). Agreed (`specs/resources.md` §7.2, reone).
    pub voice_dir: &'static str,
    /// Whether `patch.erf` in the game root is indexed. KotOR I only. Agreed
    /// (`specs/resources.md` O4: xoreos indexes it for KotOR I only).
    pub patch_erf: bool,
    /// Whether a module's `X_dlg.erf` is one of its capsules. KotOR II only.
    /// Agreed (`specs/resources.md` RL3: xoreos, reone, KotOR.js, PyKotor).
    pub module_dlg_erf: bool,
    /// Whether a module's base `.rim` outranks its `_s.rim` when no `.mod`
    /// exists. KotOR I: false (`_s.rim` first, `specs/resources.md` RL4).
    /// KotOR II: true (medium confidence).
    pub module_rim_before_s_rim: bool,
    /// The `Override/` folders indexed. KotOR I: the top level and
    /// `textures` (ADR-0007 amendment 2). KotOR II: the top level only,
    /// provisional (PyKotor alone).
    pub override_scope: DirScope,
    /// Evidence for [`GameTraits::override_scope`].
    pub override_scope_evidence: Evidence,
    /// The module New Game starts in when the configuration names none.
    /// Both are provisional.
    pub default_new_game_module: &'static str,
    /// The `classes.2da` labels the creation screen offers (lowercase,
    /// matched ignoring ASCII case). KotOR I: soldier, scout, scoundrel.
    /// KotOR II: jediguardian, jediconsular, jedisentinel (every `classes.2da`
    /// row of either game has rows 0 to 5 in the same order; KotOR II marks
    /// its prestige classes `playerclass` too, so the label list is the
    /// screen). KotOR II provisional.
    pub creation_class_labels: &'static [&'static str],
    /// The label of the `classes.2da` row the default player takes when a
    /// run names no class. KotOR I: `scout`. KotOR II:
    /// `jediguardian`, **provisional**: the first class its screen offers.
    pub default_player_class_label: &'static str,
    /// Whether a conversation passes over a link whose entry names a
    /// `Speaker` tag that matches no object (ADR-0018 amendments 22 and 26).
    /// KotOR I: true, inferred from its content (one Star Forge trigger).
    /// KotOR II: false, **provisional**: its telepathy conversations open on
    /// lines by a speaker who is not in the area, and the owner speaks them
    pub absent_speaker_passes_over: bool,
    /// Whether text in braces is a note for the makers that no player sees
    /// (ADR-0018 amendment 48). KotOR I: false, its talk table has no braces.
    /// KotOR II: true, about 11,000 of its strings hold one.
    pub braces_hold_notes: bool,
    /// The most rows a table may have after a mod patched it, by file name; a
    /// patch that goes over is refused, as HoloPatcher does (ADR-0054
    /// amendment 3). KotOR I: three tables. KotOR II: none, its own
    /// `placeables.2da` and `upgrade.2da` are far longer.
    pub twoda_row_caps: &'static [(&'static str, usize)],
    /// Whether the collision ray of a conversation's dynamic shot starts at the
    /// speaker, but for the wide shot (ADR-0029 amendment 30). KotOR I: false,
    /// it starts at the point the camera aims at. KotOR II: true, by a
    /// behaviour description.
    pub camera_ray_from_speaker: bool,
    /// How many ticks after `PlayMovie` a conversation that a script starts
    /// begins at the earliest (ADR-0018 amendment 50). KotOR I: 0, two of its
    /// scripts do both and need no wait. KotOR II: 30, **provisional**:
    /// original saves show that what a script put off by 12 ticks is done
    /// before the conversation it starts behind a film.
    pub conversation_waits_after_film: u32,
    /// Whether `SwitchPlayerCharacter` from the main character to a companion
    /// sets the main character aside at once: a snapshot is kept in the
    /// party table, its creature leaves the module and the companion becomes
    /// the module's player creature; `SwitchPlayerCharacter(-1)` makes the
    /// main character again where the companion stands, with its worn gear
    /// (ADR-0027 amendment 23). KotOR I: false (amendment 15: the main
    /// character stays in the module and a member only takes the lead).
    /// KotOR II: true (medium
    /// confidence).
    pub switch_sets_protagonist_aside: bool,
    /// Whether a door placed in an area goes by the tag its placement gives
    /// it rather than its template's. Measured in original saves wherever the
    /// two differ: KotOR I false, KotOR II true. A trigger goes by its
    /// template's tag in both games.
    pub placement_names_doors: bool,
    /// Whether the credits are a film its scripts queue rather than a
    /// sequence the engine runs (`StartCreditSequence` and `credits.2da`).
    /// `EndGame(0)` is then the campaign's end: the script header says the
    /// call returns to the start screen, and shows the death screen only when
    /// its argument is not 0 (ADR-0050 amendment 1). KotOR I: false, its
    /// losses pass 0 too. KotOR II: true, no script starts a credit sequence.
    pub credits_are_a_film: bool,
    /// Whether an NPC made from the party table (`SpawnAvailableNPC`, or a
    /// switch to one newly made available by template) is raised to 80 % of
    /// the main character's experience without joining the party (ADR-0027
    /// amendment 35). KotOR II: true, measured in original saves. KotOR I:
    /// false, not measured (raised on joining only).
    pub made_npc_gets_share: bool,
    /// What `GetNPCSelectability` answers (ADR-0027 amendment 41). KotOR II:
    /// true, 1 for a member of the party, 0 for an NPC in the party table, -1
    /// for one not in it (its own script header). KotOR I: false, the flag of
    /// `SetNPCSelectability`, 0 for an NPC not in the table.
    pub selectability_tells_membership: bool,
    /// Whether a door hit with a lightsaber ignores its hardness (provisional). KotOR II: true; its content says a lightsaber breaks a
    /// force field of hardness 125, and no item carries the door-sabering
    /// property. KotOR I: false, no such door is known.
    pub lightsabers_cut_doors: bool,
    /// Whether `GetLastWeaponUsed` is replaced at each delivered strike with
    /// the weapon in that strike's hand (so after a two-weapon round it is
    /// the off-hand weapon; ADR-0022 amendment 36). KotOR I: false, the main-hand weapon once per round
    /// (the earlier rule, not checked in KotOR I). KotOR II: true, medium
    /// confidence.
    pub last_weapon_per_strike: bool,
    /// The numbers of the attack round that differ (ADR-0022 amendment 39).
    pub combat: CombatTraits,
    /// Whether the range of using a placeable is the actor's personal space
    /// plus 0.75 m (ADR-0015 amendment 34). KotOR I: true (medium
    /// confidence). KotOR II: false, the fixed 1.5 m of
    /// `PLACEABLE_RANGE_MM` (its own rule is not described).
    pub use_range_follows_body: bool,
    /// How a game crafts (ADR-0065). KotOR I: none, so
    /// it has no crafting. KotOR II: components and chemicals are pools, the
    /// recipe tables are named here.
    pub craft: Option<CraftTraits>,
    /// The upgrade slot categories: which base item types
    /// have which slots. Empty (KotOR I): an item's slots are read from its
    /// own gated properties and no `UpgradeLevel` gate applies. KotOR II: the
    /// four categories.
    pub upgrade_categories: &'static [UpgradeCategory],
    /// Whether an installed upgrade brings the properties of its own template
    /// to the item (ADR-0030 amendment 25, measured in 388 original KotOR II
    /// saves). KotOR I: false, an upgrade turns on the properties of the item
    /// that name its row. KotOR II: true, and those never act.
    pub upgrades_carry_properties: bool,
    /// Whether a creature's current Force or lightsaber form (`spells.2da`
    /// rows 258 to 268) changes its combat, its Force-point regeneration in
    /// combat and the Force-point cost of its powers. KotOR I: false (it has no forms). KotOR II: true,
    /// medium confidence.
    pub force_forms: bool,
    /// Whether a Force power's cost follows `forceadjust.2da`, the caster's
    /// Charisma and the room's Force rating rather
    /// than KotOR I's fixed alignment percent table.
    /// KotOR I: false. KotOR II: true, medium confidence.
    pub force_adjust_cost: bool,
    /// Whether the Force rating of the room a creature is in moves its three
    /// saving throws: added at alignment 60 or above, taken off at 40 or
    /// below. KotOR I: false (its areas have no
    /// ratings). KotOR II: true (a behaviour description, medium confidence).
    pub room_force_moves_saves: bool,
    /// Whether the maximum Force points follow Wisdom alone, on **every**
    /// character level and not only the Jedi ones, the main character's first
    /// level giving nothing (measured in original saves). KotOR I:
    /// false, Wisdom and Charisma on each Jedi level.
    /// KotOR II: true.
    pub force_points_follow_wisdom: bool,
    /// How many local booleans an object has (`SetLocalBoolean` indices 0 to
    /// this less one), measured in original saves: KotOR I 96 (3 words),
    /// KotOR II 160 (5 words). An index past the end is refused and counted.
    pub local_booleans: i32,
    /// How many local numbers an object has, measured the same way: KotOR I
    /// 8, KotOR II 32.
    pub local_numbers: i32,
    /// Feats that add flat maximum hit points: `(feat.2da row, points)`. KotOR I: none. KotOR II: row 206 (War Veteran) adds 25.
    pub hit_point_feats: &'static [(i32, i32)],
    /// Feats of a party member that raise the experience the player earns:
    /// `(feat.2da row, from level, per cent)`, the best one counts. KotOR I: none. KotOR II: row 202 (Mentor) 3, 5 and 7 per
    /// cent from levels 1, 7 and 13.
    pub experience_feats: &'static [(i32, i32, i32)],
    /// Whether `ActionLockObject` run by a door on itself locks it. KotOR I: true, provisional. KotOR II: false, measured in
    /// original saves: doors a script shuts and locks this way are left shut
    /// and unlocked.
    pub door_locks_itself: bool,
    /// Whether the party members other than the leader enter the trigger
    /// polygons an arrival places them in, on the first update after it
    /// (ADR-0012 amendment 40). KotOR I: true, from a behaviour description
    /// (medium confidence). KotOR II: false, pending research: they count as
    /// inside and enter only by walking in (amendment 13), since the main
    /// character placed in the Ebon Hawk's exit trigger behind a leading
    /// companion would take the party straight off the ship.
    pub followers_enter_at_arrival: bool,
    /// Whether the free-spot search of a jump or a created creature steps
    /// outward by the creature's personal space (rings and candidates that
    /// far apart) instead of 1.0 m (ADR-0015 amendment 35). KotOR I: false.
    /// KotOR II: true (a behaviour description, medium confidence).
    pub placement_steps_by_personal_space: bool,
    /// How far, in millimetres, an arrival looks for a usable point when the
    /// point it was given is not one: `(leader, follower)`, the leader's
    /// from the arrival point and a follower's from its formation point
    /// (ADR-0012 amendments 42 and 45). Both games: 20 m and 10 m (a
    /// behaviour description, medium confidence).
    pub arrival_search_mm: (i64, i64),
    /// The area map's marker domain in map units, `(width, height)`: the
    /// grid's rows follow its proportions and the mini-map's 120-unit window
    /// is a share of its width (ADR-0048 amendment 5). KotOR I: 440 by 256,
    /// the first 440 columns of the 512-wide picture. KotOR II: 588 by 294,
    /// spread over the whole picture (a behaviour description, medium
    /// confidence).
    pub map_domain: (i32, i32),
    /// Whether an instant-flag cast that reaches execution while a combat
    /// round is started re-initiates the round (clock reset, 1,500 ms
    /// deadline) and delivers at once (ADR-0028, amendment "an instant cast
    /// restarts a started round").
    /// KotOR I: true, from a behaviour description (medium confidence).
    /// KotOR II: false, not established.
    pub instant_cast_restarts_round: bool,
    /// Whether a queued surrender whose creature is the party member selected
    /// for direct control when it executes ends without acting (ADR-0012
    /// amendment 41). KotOR II: true, from a behaviour description; KotOR I:
    /// false, not established.
    pub queued_surrender_skips_controlled: bool,
    /// Whether a lock's grade (`OpenLockDiff`, 1 to 3) gives its difficulty
    /// instead of `OpenLockDC` (ADR-0030 amendment 24). KotOR I has
    /// no grades. KotOR II: measured in the message logs of original saves.
    pub graded_locks: bool,
    /// What a mine attached to a lock adds to its blast, by row of
    /// `traps.2da` (ADR-0030 amendment 27); a mine not
    /// listed adds 0. `None`: the game has no such action. KotOR I: none.
    /// KotOR II: fragmentation, plasma and sonic mines 3 (average), 9
    /// (deadly, strong) and 12 (devastating).
    pub lock_blast: Option<&'static [(i32, i32)]>,
    /// The mastery family of each class beyond the three Jedi ones:
    /// `(classes.2da row, family)`, the family being the row of its Jedi
    /// class, 3 to 5. With any listed, every family on the class
    /// list gives its benefit once. KotOR I: none, the first Jedi class
    /// alone counts. KotOR II: the six prestige classes.
    pub mastery_families: &'static [(i32, i32)],
    /// The ability light mastery raises for the Consular family, 0 to 5 in
    /// the script order. KotOR I: Charisma. KotOR II: Wisdom.
    pub light_consular_ability: i32,
    /// What dark mastery adds to the Sentinel family's Dexterity;
    /// 0 gives immunity to poison instead. KotOR I: 0. KotOR II: 3.
    pub dark_sentinel_dexterity: i32,
    /// Whether companions hold mastery too: its abilities and weapon
    /// dice and the Force points, but not the hit points of a raised
    /// Constitution, which the saved maximums lack. KotOR I: false, the
    /// player alone. KotOR II: true.
    pub companions_hold_mastery: bool,
    /// The highest alignment at which a body shows its dark texture
    /// (`appearance.2da` `tex<letter>evil`), where the table has one. KotOR I:
    /// 30. KotOR II: 40.
    pub dark_body_up_to: i32,
    /// `appearance.2da` rows of one body for the light and for the dark side,
    /// `(usual, dark)`: the dark one is shown from [`Self::dark_body_up_to`]
    /// down. A content row, so it is data here. KotOR I:
    /// none. KotOR II: the Handmaiden's own clothes.
    pub dark_appearance_rows: &'static [(i32, i32)],
    /// Whether the main character's poison ends when the party changes area
    /// KotOR I: true, seen in the original. KotOR
    /// II: false, not known.
    pub player_poison_ends_on_travel: bool,
    /// The `visualeffects.2da` rows of the beam looks: a lasting visual effect
    /// with one of them stays on a body, as beams do (ADR-0026 amendment 51, a
    /// behaviour description, high confidence). Content rows, so they are data
    /// here. KotOR I: sixteen. KotOR II: the same and two spray beams.
    pub beam_looks: &'static [i32],
    /// A script's animation number above this one is a row of
    /// `animations.2da`, the rest after it. KotOR I: none,
    /// such a number is unknown (no script has one). KotOR II: 10000.
    pub script_animation_rows_above: Option<i32>,
    /// The last creature animation constant a negative duration starts at
    /// once, without an action. KotOR I: 32. KotOR II: 46,
    /// and every row of `animations.2da`.
    pub last_direct_animation: i32,
    /// Whether `ANIMATION_LOOPING_WORSHIP` (4) plays the meditate clip on a
    /// creature. KotOR I: false, it is unknown. KotOR II: true.
    pub worship_meditates: bool,
    /// Whether `GetPCSpeaker` answers the creature under direct control, a
    /// companion that leads the party included. KotOR I: false, always the
    /// main character. KotOR II: true.
    pub pc_speaker_is_the_leader: bool,
    /// Whether `ActionStartConversation` clears the queue it joins before it
    /// joins it, unless its `bDontClearAllActions` is set (ADR-0018 amendment
    /// 44). KotOR I: false, its start has no such argument. KotOR II: true,
    /// from a behaviour description (medium confidence).
    pub start_clears_its_queue: bool,
    /// Whether a conversation start a delayed script makes while a
    /// conversation runs adds nothing (ADR-0018 amendment 44). Both games:
    /// false, so such a start waits as any scripted start does (amendment
    /// 39). KotOR II's description says it adds nothing, but a Nar Shaddaa
    /// scene marks itself played and then starts its conversation half a
    /// second later, while its own conversation still runs: it would be lost
    /// for good. KotOR I: not described.
    pub delayed_start_dropped_while_talking: bool,
    /// Whether a scripted conversation start adds nothing when the first
    /// party slot is filled and every member of the first three slots has no
    /// hit points left, conversation or not (ADR-0018 amendment 44). KotOR I:
    /// false, not described. KotOR II: true, from a behaviour description
    /// (medium confidence, the health reading inferred).
    pub start_needs_a_living_party: bool,
    /// Whether the script queries that look objects up or list them (by tag,
    /// nearest creature, nearest object) stop finding an ordinary dead
    /// creature once the original's removal delay has passed (its
    /// `destroyobjectdelay` seconds, 3 s when blank), although the body still
    /// lies (ADR-0025 amendment 32). KotOR I: true, measured in original
    /// saves (they hold almost no ordinary dead creature). KotOR II: false
    /// (its saves hold many bodies).
    pub script_queries_skip_removed_bodies: bool,
    /// Whether an item taken off goes into the party's pack by its name alone,
    /// not by base item and name as one gained does.
    /// KotOR I: false (no original save has a pack out of order). KotOR II:
    /// true.
    pub unequipped_items_go_by_name: bool,
    /// `spells.2da` rows that make `GetHasSkill` true for Stealth without a
    /// rank and let their holder enter stealth without a rank or a worn
    /// generator, and `feat.2da` rows that do. KotOR I: none.
    /// KotOR II: the three tiers of Force Camouflage, and the Personal
    /// Cloaking Shield.
    pub stealth_without_ranks: (&'static [i32], &'static [i32]),
    /// What knowing a `spells.2da` row adds to the Stealth skill, at all
    /// times (in or out of stealth, with or without a unit worn): only the
    /// highest row held counts. A holder of a `stealth_without_ranks` power
    /// with no rank in Stealth also counts one rank. KotOR I: none. KotOR II:
    /// Improved Force Camouflage 4, Master Force Camouflage 8 (the powers'
    /// descriptions give the figures; that they hold at all times is
    /// provisional).
    pub stealth_power_bonus: &'static [(i32, i32)],
    /// Whether a template name over 16 bytes in a module's object list is cut
    /// to its first 16. KotOR I: false, the object goes
    /// without its template (`specs/resources.md` N3; not asked for that
    /// game). KotOR II: true.
    pub long_template_names_are_cut: bool,
    /// Feats the main character starts with that no class table grants. KotOR I: none. KotOR II: row 206 (War Veteran).
    pub main_character_feats: &'static [i32],
    /// Whether a creature with a `MultiplierSet` grows with the main
    /// character's level by `autobalance.2da`. KotOR I: false (it
    /// has neither the field nor the table). KotOR II: true.
    pub creature_balance: bool,
    /// The multiplier set of a creature whose template has no
    /// `MultiplierSet` field; a template that says 0 stays unbalanced.
    /// KotOR I: none. KotOR II: 3 (measured in original saves).
    pub absent_multiplier_set: Option<i32>,
    /// Whether `AddMultiClass` on a creature that already holds two classes
    /// overwrites the second slot with the new class at level 0 (the first
    /// slot stays). KotOR I: false, the call is refused (ADR-0052). KotOR II: true (medium confidence).
    pub multiclass_overwrites_second_slot: bool,
    /// Whether the experience `AddMultiClass` gives is `exptable[hit dice] -
    /// experience` (the threshold of the level after the current hit dice)
    /// and only when positive. KotOR I: false, the first threshold above the
    /// experience held. KotOR II: true.
    pub multiclass_xp_from_hit_dice: bool,
    /// The `spells.2da` `usertype` values of a Force power a level-up may
    /// offer. KotOR I: 1. KotOR II: 1 and 5.
    pub force_power_user_types: &'static [i32],
    /// `classes.2da` rows whose `spells.2da` level column is not the end of
    /// the class label (a `(class row, column)` pair, column lowercase). The
    /// others are found by the label. KotOR II: the weapon master
    /// (provisional, the column name is the research's).
    pub power_level_columns: &'static [(i32, &'static str)],
    /// The classes whose levels count as Force-user levels (the Unarmed
    /// Specialist feats and the form grants read their sum). KotOR I: none.
    /// KotOR II: 3 to 5 and 11 to 16.
    pub force_user_classes: &'static [i32],
    /// The feats granted by total Force-user levels instead of class levels:
    /// an inclusive `feat.2da` row range. KotOR I: none. KotOR II: 212 to
    /// 219.
    pub force_user_level_feats: Option<(i32, i32)>,
    /// Force powers granted automatically on reaching a class level, on any
    /// level-up of a spellcaster class. KotOR I: none.
    pub class_power_grants: &'static [ClassPowerGrant],
    /// The classes that grant [`GameTraits::form_grants`]. KotOR I: none.
    /// KotOR II: 3 to 5.
    pub form_grant_classes: &'static [i32],
    /// `(total Force-user level, spells.2da row)` of the forms the classes of
    /// [`GameTraits::form_grant_classes`] grant. KotOR II: levels 11 to 14
    /// (the pairing in the order the research lists the rows is
    /// provisional).
    pub form_grants: &'static [(i32, i32)],
    /// The script variables the engine keeps about the player's alignment,
    /// and the script that reads them (ADR-0027 amendment 45). KotOR I:
    /// none. KotOR II: `G_PC_Align_Val` and the two totals.
    pub alignment_story: Option<AlignmentStory>,
    /// The global number (lowercase) in which the engine keeps the main
    /// character's level for the scripts (ADR-0027 amendment 49). KotOR I:
    /// none. KotOR II: `G_PC_LEVEL`.
    pub level_global: Option<&'static str>,
    /// Whether a companion's influence moves its alignment towards or away
    /// from the player's. KotOR I: false (it
    /// has no influence routines). KotOR II: true, medium confidence.
    pub influence_alignment_drift: bool,
    /// Companion tags (lowercase, matched ignoring ASCII case) whose alignment
    /// does not drift: it is held at its base alignment. A content name, so it is data here and not an engine test.
    /// KotOR I: none. KotOR II: `kreia`.
    pub influence_drift_exempt_tags: &'static [&'static str],
    /// Whether a level's skill points are halved (ADR-0026 amendment 53).
    /// KotOR I: true. KotOR II: false, its `skillpointbase` is the number
    /// itself; measured in original saves.
    pub skill_points_halved: bool,
    /// Whether a class skill of any class held costs one point a rank, not
    /// only one of the class advanced. KotOR I: false. KotOR II: true,
    /// measured in original saves.
    pub class_skills_of_any_class: bool,
    /// Feats that make a skill a class skill: `(feat.2da row, skills.2da
    /// row)`. KotOR I: none. KotOR II: rows 183 to 189 (the Repair one measured
    /// in original saves).
    pub class_skill_feats: &'static [(i32, i32)],
    /// The caps on summed effects (ADR-0026 amendment 52). KotOR I: 10, 20,
    /// 20 and 50 on the net, damage uncapped. KotOR II: higher, each side cut
    /// first; a behaviour description, medium confidence.
    pub effect_caps: EffectCaps,
    /// Whether Evasion takes no damage, instead of half, on a passed Reflex
    /// save. KotOR I: false. KotOR II: true, as the feat's description says.
    pub evasion_voids_damage: bool,
    /// Whether the Survival feat raises every save below half vitality.
    /// KotOR I: false (no such feat). KotOR II: true.
    pub survival_raises_saves: bool,
    /// What the three tiers of Force Focus add to the save difficulty of a
    /// power (ADR-0028). KotOR I: 1, 2, 4. KotOR II: 2, 3, 4.
    pub force_focus_dc: [i32; 3],
    /// What the three Force Scream powers add to it. KotOR I: 0 (it has none).
    /// KotOR II: 5, medium confidence.
    pub force_scream_dc: i32,
    /// The save difficulty a script reads where no creature casts. KotOR I:
    /// 10, provisional. KotOR II: 14, medium confidence.
    pub save_dc_without_creature: i32,
    /// KotOR II's deflection rules (ADR-0022 amendment 40): only an energy
    /// weapon's bolt can be deflected, a deflection decrease subtracts, the
    /// weapon master's Deflect feat adds and the shooter's Precise Shot
    /// subtracts. KotOR I: false.
    pub deflection_weighs_weapon_and_feats: bool,
    /// The tiers of Wookiee Toughness above the first, highest first:
    /// `(feat.2da row, tier)`. KotOR I: none. KotOR II: rows 225 and 224.
    pub wookiee_toughness_tiers: &'static [(i32, i32)],
    /// The feats that take a share of every hit off before Toughness:
    /// `(feat.2da row, per cent)`; the greatest held counts alone (ADR-0026
    /// amendment 56). KotOR I: none. KotOR II: Ignore Pain and Inner Strength.
    pub damage_cut_feats: &'static [(i32, i32)],
    /// The per cent of the weapon's own damage that Improved and Master
    /// Toughness take where it is more than their 2 points. KotOR I: 0.
    /// KotOR II: 10, measured in original saves.
    pub toughness_percent: i32,
    /// Whether the Mine Immunity and Point Guard feats keep mines from firing
    /// under their holder and under the party it leads. KotOR I has neither.
    pub mine_feats: bool,
    /// Whether an area's `Grass_Emissive` is the colour its grass has,
    /// whatever light falls on the floor. KotOR I has no such property and
    /// lights its grass as the floor under it.
    pub grass_has_own_colour: bool,
    /// Whether damage resistance comes after the damage feats instead of
    /// before them. KotOR I: false. KotOR II: true, measured.
    pub resistance_after_feats: bool,
    /// Whether standing still counts for sight as it does for hearing when a
    /// creature looks for a sneaking one (ADR-0030 amendment 29). KotOR I:
    /// false. KotOR II: true, medium confidence.
    pub sight_reads_posture: bool,
    /// The Pazaak rules that differ (ADR-0043 amendment 4).
    pub pazaak: PazaakTraits,
    /// How a tutorial window finds its text (ADR-0029 amendment 26). KotOR I:
    /// three numbered windows, named by `nwscript.nss` word for word as the
    /// table labels its rows. KotOR II: its `nwscript.nss` says the number is
    /// the row, and its table has a set of messages for each platform.
    pub tutorial: TutorialTraits,
    /// Whether the original save format carries KotOR II's additions
    /// the party table's pools, swoop rows,
    /// puppets and influence list, the summary's extra fields, and the
    /// creature fields `CurrentForm`, `BonusForcePoints`, `BaseCNPCAlignment`
    /// and `AssignedPup`. KotOR I: false, so a save of it applies none of them
    /// (a KotOR II save under a KotOR I profile is refused). KotOR II: true,
    /// medium confidence (the labels are the research's, unverified against a
    /// real file).
    pub original_save_k2_fields: bool,
}

/// A Force power a class grants on reaching a class level
/// ([`GameTraits::class_power_grants`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassPowerGrant {
    /// The `classes.2da` row.
    pub class: i32,
    /// The class level at which the power is granted.
    pub class_level: i32,
    /// The `spells.2da` row.
    pub spell: i32,
}

const fn grant(class: i32, class_level: i32, spell: i32) -> ClassPowerGrant {
    ClassPowerGrant {
        class,
        class_level,
        spell,
    }
}

/// KotOR II's milestone powers: Jedi Master 12, Jedi
/// Watchman 13, Sith Marauder 14, Sith Lord 15, Sith Assassin 16.
const K2_CLASS_POWER_GRANTS: &[ClassPowerGrant] = &[
    grant(12, 1, 167),
    grant(12, 5, 168),
    grant(12, 9, 169),
    grant(12, 13, 170),
    grant(12, 17, 171),
    grant(13, 1, 156),
    grant(13, 7, 157),
    grant(13, 13, 158),
    grant(14, 1, 164),
    grant(14, 5, 165),
    grant(14, 9, 166),
    grant(15, 1, 144),
    grant(15, 5, 145),
    grant(15, 9, 146),
    grant(15, 13, 147),
    grant(15, 17, 148),
    grant(16, 1, 156),
    grant(16, 7, 157),
    grant(16, 13, 158),
];

/// The attack-round numbers that differ between the games
/// ([`GameTraits::combat`], ADR-0022 amendment 39, `specs/combat.md`
/// section 13). Values by rank are for ranks 1 to 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatTraits {
    /// Whether a positive Strength modifier counts half in the damage of an
    /// off-hand melee hit and one and a half times in that of a two-handed or
    /// double weapon with nothing else in the off hand (fractions dropped; a
    /// penalty counts whole). KotOR I: false, whole in either hand.
    pub strength_follows_grip: bool,
    /// Flurry's attack modifier.
    pub flurry_attack: [i32; 3],
    /// Flurry's modifier to its user's own defence.
    pub flurry_defence: [i32; 3],
    /// What Power Attack and Power Blast add to the damage.
    pub power_damage: [i32; 3],
    /// What they add to the critical multiplier, at every rank.
    pub power_multiplier: u32,
    /// Whether a critical hit of their round's first attack can knock the
    /// target down.
    pub power_knockdown: bool,
    /// Whether the Superior Two-Weapon Fighting feats exist.
    pub superior_two_weapon: bool,
    /// The most extra main-hand attacks the effects on a creature give it in
    /// a round. `None`: no limit is known.
    pub effect_attack_limit: Option<u32>,
    /// Whether the main character's Charisma modifier helps the attack rolls
    /// of the other party members.
    pub charisma_leads_party: bool,
    /// Whether the dual strike feats (a party member's bonus against an enemy
    /// another member attacks) and the targeting feats (a bonus to ranged
    /// attacks) exist.
    pub team_and_targeting_feats: bool,
    /// Whether knowing the third or the sixth tier of Inspire Followers or
    /// Crush Opposition changes attack rolls without a cast.
    pub standing_attack_powers: bool,
    /// What a melee attack on a creature with a ranged weapon in its right
    /// hand adds to hit.
    pub melee_on_ranged_attack: i32,
    /// What a ranged attack within `CLOSE_RANGE_MM` adds to hit.
    pub close_ranged_attack: i32,
    /// Whether the Close Combat feats exist: each takes 2 off the first of
    /// the two when its holder is the target and adds 1 to the second when
    /// its holder shoots.
    pub close_combat_feats: bool,
    /// Whether the Superior Weapon Focus: Lightsaber feats exist.
    pub superior_saber_focus: bool,
    /// Whether the damage feats of the Weapon Master (melee) and the Sith
    /// Marauder (any weapon) exist: 2, 4 or 6 points by rank.
    pub prestige_damage_feats: bool,
    /// Whether the Unarmed Specialist and Echani Strike feats exist: a
    /// four-sided die per rank each on a hit with bare hands, and the
    /// knockdown of Echani Strike.
    pub unarmed_feats: bool,
}

/// How a game crafts ([`GameTraits::craft`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftTraits {
    /// The `baseitems.2da` `itemtype` of the components item: picked up, it
    /// becomes the party's component pool.
    pub components_item_type: i32,
    /// The `itemtype` of the chemicals item.
    pub chemicals_item_type: i32,
    /// The workbench's default recipe table (a 2DA resref); a table whose
    /// name starts with it is an override table (`sOverride2DA`).
    pub workbench_table: &'static str,
    /// The lab station's recipe table.
    pub lab_table: &'static str,
}

/// One upgrade slot category ([`GameTraits::upgrade_categories`]): the base items of these `itemtype`s have these slots, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpgradeCategory {
    /// The `baseitems.2da` `itemtype` values of the category.
    pub item_types: &'static [i32],
    /// The `UpgradeType` of each slot, ascending (a repeated value is two
    /// slots of that type).
    pub slot_types: &'static [u8],
}

const K1_TRAITS: GameTraits = GameTraits {
    game: GameId::K1,
    executable: "swkotor.exe",
    voice_dir: "streamwaves",
    patch_erf: true,
    module_dlg_erf: false,
    module_rim_before_s_rim: false,
    override_scope: DirScope::TopLevelAndTextures,
    override_scope_evidence: Evidence::Agreed,
    default_new_game_module: "end_m01aa",
    creation_class_labels: &["soldier", "scout", "scoundrel"],
    default_player_class_label: "scout",
    absent_speaker_passes_over: true,
    braces_hold_notes: false,
    twoda_row_caps: &[
        ("placeables.2da", 256),
        ("upcrystals.2da", 256),
        ("upgrade.2da", 32),
    ],
    camera_ray_from_speaker: false,
    conversation_waits_after_film: 0,
    switch_sets_protagonist_aside: false,
    placement_names_doors: false,
    credits_are_a_film: false,
    made_npc_gets_share: false,
    selectability_tells_membership: false,
    lightsabers_cut_doors: false,
    last_weapon_per_strike: false,
    combat: CombatTraits {
        strength_follows_grip: false,
        flurry_attack: [-4, -2, -1],
        flurry_defence: [-4, -2, -1],
        power_damage: [5, 8, 10],
        power_multiplier: 0,
        power_knockdown: false,
        superior_two_weapon: false,
        effect_attack_limit: None,
        charisma_leads_party: false,
        team_and_targeting_feats: false,
        standing_attack_powers: false,
        melee_on_ranged_attack: 10,
        close_ranged_attack: 10,
        close_combat_feats: false,
        superior_saber_focus: false,
        prestige_damage_feats: false,
        unarmed_feats: false,
    },
    use_range_follows_body: true,
    craft: None,
    upgrade_categories: &[],
    upgrades_carry_properties: false,
    force_forms: false,
    force_adjust_cost: false,
    room_force_moves_saves: false,
    force_points_follow_wisdom: false,
    local_booleans: 96,
    local_numbers: 8,
    hit_point_feats: &[],
    experience_feats: &[],
    door_locks_itself: true,
    followers_enter_at_arrival: true,
    placement_steps_by_personal_space: false,
    arrival_search_mm: (20_000, 10_000),
    map_domain: (440, 256),
    instant_cast_restarts_round: true,
    queued_surrender_skips_controlled: false,
    graded_locks: false,
    lock_blast: None,
    mastery_families: &[],
    light_consular_ability: 5,
    dark_sentinel_dexterity: 0,
    companions_hold_mastery: false,
    dark_body_up_to: 30,
    dark_appearance_rows: &[],
    player_poison_ends_on_travel: true,
    beam_looks: &[
        2026, 2027, 2028, 2029, 2037, 2038, 2049, 2050, 2051, 2052, 2053, 2061, 2065, 2066, 4037,
        6000,
    ],
    script_animation_rows_above: None,
    last_direct_animation: 32,
    worship_meditates: false,
    pc_speaker_is_the_leader: false,
    start_clears_its_queue: false,
    delayed_start_dropped_while_talking: false,
    start_needs_a_living_party: false,
    script_queries_skip_removed_bodies: true,
    unequipped_items_go_by_name: false,
    stealth_without_ranks: (&[], &[]),
    stealth_power_bonus: &[],
    long_template_names_are_cut: false,
    main_character_feats: &[],
    creature_balance: false,
    absent_multiplier_set: None,
    multiclass_overwrites_second_slot: false,
    multiclass_xp_from_hit_dice: false,
    force_power_user_types: &[1],
    power_level_columns: &[],
    force_user_classes: &[],
    force_user_level_feats: None,
    class_power_grants: &[],
    form_grant_classes: &[],
    form_grants: &[],
    alignment_story: None,
    level_global: None,
    influence_alignment_drift: false,
    influence_drift_exempt_tags: &[],
    skill_points_halved: true,
    class_skills_of_any_class: false,
    class_skill_feats: &[],
    effect_caps: EffectCaps {
        ability: EffectCap::net(10),
        attack: EffectCap::net(20),
        save: EffectCap::net(20),
        skill: EffectCap::net(50),
        damage: None,
    },
    evasion_voids_damage: false,
    survival_raises_saves: false,
    force_focus_dc: [1, 2, 4],
    force_scream_dc: 0,
    save_dc_without_creature: 10,
    deflection_weighs_weapon_and_feats: false,
    wookiee_toughness_tiers: &[],
    damage_cut_feats: &[],
    toughness_percent: 0,
    mine_feats: false,
    grass_has_own_colour: false,
    resistance_after_feats: false,
    sight_reads_posture: false,
    pazaak: PazaakTraits {
        special_cards: false,
        full_table_wins: false,
        player_stands_when_ahead: false,
        random_deck_rows: Some(4),
        tutorial_card_below: None,
    },
    tutorial: TutorialTraits {
        windows: Some(&[
            (0, "start_swoop_race"),
            (1, "return_to_base"),
            (2, "movement_keys"),
        ]),
        message_column: "message",
    },
    original_save_k2_fields: false,
};

const K2_TRAITS: GameTraits = GameTraits {
    game: GameId::K2,
    executable: "swkotor2.exe",
    voice_dir: "streamvoice",
    patch_erf: false,
    module_dlg_erf: true,
    module_rim_before_s_rim: true,
    override_scope: DirScope::OneLevel,
    override_scope_evidence: Evidence::Agreed,
    default_new_game_module: "001ebo",
    creation_class_labels: &["jediguardian", "jediconsular", "jedisentinel"],
    default_player_class_label: "jediguardian",
    absent_speaker_passes_over: false,
    braces_hold_notes: true,
    twoda_row_caps: &[],
    camera_ray_from_speaker: true,
    conversation_waits_after_film: 30,
    switch_sets_protagonist_aside: true,
    placement_names_doors: true,
    credits_are_a_film: true,
    made_npc_gets_share: true,
    selectability_tells_membership: true,
    lightsabers_cut_doors: true,
    last_weapon_per_strike: true,
    combat: CombatTraits {
        strength_follows_grip: true,
        flurry_attack: [-4, -2, 0],
        flurry_defence: [-2, -1, 0],
        power_damage: [3, 7, 12],
        power_multiplier: 1,
        power_knockdown: true,
        superior_two_weapon: true,
        effect_attack_limit: Some(2),
        charisma_leads_party: true,
        team_and_targeting_feats: true,
        standing_attack_powers: true,
        melee_on_ranged_attack: 6,
        close_ranged_attack: 0,
        close_combat_feats: true,
        superior_saber_focus: true,
        prestige_damage_feats: true,
        unarmed_feats: true,
    },
    use_range_follows_body: false,
    craft: Some(CraftTraits {
        components_item_type: 51,
        chemicals_item_type: 50,
        workbench_table: "itemcreate",
        lab_table: "chemicalcreate",
    }),
    upgrades_carry_properties: true,
    upgrade_categories: &[
        UpgradeCategory {
            item_types: &[39, 40, 41],
            slot_types: &[0, 0, 1, 2, 3],
        },
        UpgradeCategory {
            item_types: &[3, 4, 5],
            slot_types: &[4, 5, 6],
        },
        UpgradeCategory {
            item_types: &[0, 1, 2],
            slot_types: &[7, 8, 9],
        },
        UpgradeCategory {
            item_types: &[31, 32, 33, 34, 35, 36, 37, 38],
            slot_types: &[10, 11],
        },
    ],
    force_forms: true,
    force_adjust_cost: true,
    room_force_moves_saves: true,
    force_points_follow_wisdom: true,
    local_booleans: 160,
    local_numbers: 32,
    hit_point_feats: &[(206, 25)],
    experience_feats: &[(202, 1, 3), (202, 7, 5), (202, 13, 7)],
    door_locks_itself: false,
    followers_enter_at_arrival: false,
    placement_steps_by_personal_space: true,
    arrival_search_mm: (20_000, 10_000),
    map_domain: (588, 294),
    instant_cast_restarts_round: false,
    queued_surrender_skips_controlled: true,
    graded_locks: true,
    lock_blast: Some(&[
        (4, 3),
        (5, 9),
        (7, 3),
        (8, 9),
        (15, 3),
        (16, 9),
        (19, 9),
        (20, 12),
        (21, 9),
        (22, 12),
        (25, 9),
        (26, 12),
    ]),
    mastery_families: &[(11, 3), (12, 4), (13, 5), (14, 3), (15, 4), (16, 5)],
    light_consular_ability: 4,
    dark_sentinel_dexterity: 3,
    companions_hold_mastery: true,
    dark_body_up_to: 40,
    dark_appearance_rows: &[(454, 669)],
    player_poison_ends_on_travel: false,
    beam_looks: &[
        2026, 2027, 2028, 2029, 2037, 2038, 2049, 2050, 2051, 2052, 2053, 2061, 2065, 2066, 2068,
        2069, 4037, 6000,
    ],
    script_animation_rows_above: Some(10_000),
    last_direct_animation: 46,
    worship_meditates: true,
    pc_speaker_is_the_leader: true,
    start_clears_its_queue: true,
    delayed_start_dropped_while_talking: false,
    start_needs_a_living_party: true,
    script_queries_skip_removed_bodies: false,
    unequipped_items_go_by_name: true,
    stealth_without_ranks: (&[156, 157, 158], &[201]),
    stealth_power_bonus: &[(158, 8), (157, 4)],
    long_template_names_are_cut: true,
    main_character_feats: &[206],
    creature_balance: true,
    absent_multiplier_set: Some(3),
    multiclass_overwrites_second_slot: true,
    multiclass_xp_from_hit_dice: true,
    force_power_user_types: &[1, 5],
    power_level_columns: &[(11, "weapmstr")],
    force_user_classes: &[3, 4, 5, 11, 12, 13, 14, 15, 16],
    force_user_level_feats: Some((212, 219)),
    class_power_grants: K2_CLASS_POWER_GRANTS,
    form_grant_classes: &[3, 4, 5],
    form_grants: &[(11, 258), (12, 259), (13, 260), (14, 265)],
    alignment_story: Some(AlignmentStory {
        value: "g_pc_align_val",
        light_total: "g_pc_light_total",
        dark_total: "g_pc_dark_total",
        notice_script: "k_align_movie",
    }),
    level_global: Some("g_pc_level"),
    influence_alignment_drift: true,
    influence_drift_exempt_tags: &["kreia"],
    skill_points_halved: false,
    class_skills_of_any_class: true,
    class_skill_feats: &[
        (183, 3),
        (184, 0),
        (185, 1),
        (186, 5),
        (187, 6),
        (188, 2),
        (189, 7),
    ],
    effect_caps: EffectCaps {
        ability: EffectCap::sides(60, 90),
        attack: EffectCap::sides(60, 60),
        save: EffectCap::sides(60, 60),
        skill: EffectCap::sides(90, 90),
        damage: Some(EffectCap::sides(108, 108)),
    },
    evasion_voids_damage: true,
    survival_raises_saves: true,
    force_focus_dc: [2, 3, 4],
    force_scream_dc: 5,
    save_dc_without_creature: 14,
    deflection_weighs_weapon_and_feats: true,
    wookiee_toughness_tiers: &[(225, 3), (224, 2)],
    damage_cut_feats: &[
        (150, 5),
        (151, 10),
        (152, 15),
        (169, 5),
        (170, 10),
        (171, 15),
    ],
    toughness_percent: 10,
    mine_feats: true,
    grass_has_own_colour: true,
    resistance_after_feats: true,
    sight_reads_posture: true,
    pazaak: PazaakTraits {
        special_cards: true,
        full_table_wins: true,
        player_stands_when_ahead: true,
        random_deck_rows: None,
        tutorial_card_below: Some(13),
    },
    tutorial: TutorialTraits {
        windows: None,
        message_column: "message_pc",
    },
    original_save_k2_fields: true,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_names_round_trip() {
        for g in GameId::ALL {
            assert_eq!(GameId::parse(g.as_str()), Some(g));
            assert_eq!(g.traits().game, g);
        }
        assert_eq!(GameId::parse("TSL"), Some(GameId::K2));
        assert_eq!(GameId::parse(" K1 "), Some(GameId::K1));
        assert_eq!(GameId::parse("k3"), None);
    }

    #[test]
    fn the_engines_differ_where_the_references_agree() {
        let (k1, k2) = (GameId::K1.traits(), GameId::K2.traits());
        assert!(k1.patch_erf && !k2.patch_erf);
        assert!(!k1.module_dlg_erf && k2.module_dlg_erf);
        assert!(!k1.module_rim_before_s_rim && k2.module_rim_before_s_rim);
        assert_eq!(k1.voice_dir, "streamwaves");
        assert_eq!(k2.voice_dir, "streamvoice");
        assert_ne!(k1.executable, k2.executable);
        assert!(!k1.switch_sets_protagonist_aside && k2.switch_sets_protagonist_aside);
        assert!(!k1.placement_names_doors && k2.placement_names_doors);
        assert!(!k1.credits_are_a_film && k2.credits_are_a_film);
        assert!(!k1.made_npc_gets_share && k2.made_npc_gets_share);
        assert!(!k1.selectability_tells_membership && k2.selectability_tells_membership);
        assert!(!k1.lightsabers_cut_doors && k2.lightsabers_cut_doors);
        assert!(!k1.last_weapon_per_strike && k2.last_weapon_per_strike);
        assert!(k1.use_range_follows_body && !k2.use_range_follows_body);
        assert!(!k1.placement_steps_by_personal_space && k2.placement_steps_by_personal_space);
        assert_eq!(k1.arrival_search_mm, (20_000, 10_000));
        assert_eq!(k2.arrival_search_mm, (20_000, 10_000));
        assert_eq!((k1.map_domain, k2.map_domain), ((440, 256), (588, 294)));
        // (ADR-0065) Only KotOR II crafts.
        assert!(
            k1.craft.is_none()
                && k2.craft.is_some()
                && k1.upgrade_categories.is_empty()
                && !k1.upgrades_carry_properties
                && k2.upgrades_carry_properties
                && k2.upgrade_categories.len() == 4
        );

        // KotOR II has KotOR I's beam looks and two spray beams.
        assert_eq!((k1.beam_looks.len(), k2.beam_looks.len()), (16, 18));
        assert!(k1.beam_looks.iter().all(|v| k2.beam_looks.contains(v)));
        assert!([2068, 2069].iter().all(|v| k2.beam_looks.contains(v)));

        // Only KotOR II keeps the player's alignment for its scripts.
        assert!(k1.alignment_story.is_none() && k2.alignment_story.is_some());
        // (ADR-0027 amendment 49) So is the level kept for the scripts.
        assert!(k1.level_global.is_none() && k2.level_global == Some("g_pc_level"));
        // Only KotOR II drifts companion alignment.
        assert!(!k1.influence_alignment_drift && k2.influence_alignment_drift);
        assert!(k1.influence_drift_exempt_tags.is_empty());
        assert_eq!(k2.influence_drift_exempt_tags, ["kreia"]);
        // (ADR-0025 amendment 32) Only KotOR I's scripts lose a body early.
        assert!(k1.script_queries_skip_removed_bodies && !k2.script_queries_skip_removed_bodies);
    }

    /// (ADR-0022 amendment 39) Only KotOR II has the changed attack round.
    #[test]
    fn the_attack_round_numbers_differ() {
        let (k1, k2) = (GameId::K1.traits().combat, GameId::K2.traits().combat);
        assert!(!k1.strength_follows_grip && k2.strength_follows_grip);
        assert_eq!(k1.flurry_attack, [-4, -2, -1]);
        assert_eq!(k1.flurry_defence, k1.flurry_attack);
        assert_eq!(
            (k2.flurry_attack, k2.flurry_defence),
            ([-4, -2, 0], [-2, -1, 0])
        );
        assert_eq!((k1.power_damage, k1.power_multiplier), ([5, 8, 10], 0));
        assert_eq!((k2.power_damage, k2.power_multiplier), ([3, 7, 12], 1));
        assert!(!k1.power_knockdown && k2.power_knockdown);
        assert!(!k1.superior_two_weapon && k2.superior_two_weapon);
        assert_eq!(
            (k1.effect_attack_limit, k2.effect_attack_limit),
            (None, Some(2))
        );
        assert!(!k1.charisma_leads_party && k2.charisma_leads_party);
        assert!(!k1.team_and_targeting_feats && k2.team_and_targeting_feats);
        assert!(!k1.standing_attack_powers && k2.standing_attack_powers);
        assert_eq!(
            (k1.melee_on_ranged_attack, k1.close_ranged_attack),
            (10, 10)
        );
        assert_eq!((k2.melee_on_ranged_attack, k2.close_ranged_attack), (6, 0));
        assert!(!k1.close_combat_feats && k2.close_combat_feats);
        assert!(!k1.superior_saber_focus && k2.superior_saber_focus);
    }

    /// KotOR II has the prestige schedule; KotOR I has none.
    #[test]
    fn only_kotor_two_has_a_prestige_schedule() {
        let (k1, k2) = (GameId::K1.traits(), GameId::K2.traits());
        assert!(!k1.multiclass_overwrites_second_slot && k2.multiclass_overwrites_second_slot);
        assert!(!k1.multiclass_xp_from_hit_dice && k2.multiclass_xp_from_hit_dice);
        assert_eq!(k1.force_power_user_types, [1]);
        assert_eq!(k2.force_power_user_types, [1, 5]);
        assert!(k1.class_power_grants.is_empty() && k1.form_grants.is_empty());
        assert!(k1.force_user_classes.is_empty() && k1.force_user_level_feats.is_none());
        // A grant names a Force-user class, once per (class, level).
        for (i, g) in k2.class_power_grants.iter().enumerate() {
            assert!(k2.force_user_classes.contains(&g.class), "{g:?}");
            assert!(
                !k2.class_power_grants[..i]
                    .iter()
                    .any(|o| (o.class, o.class_level) == (g.class, g.class_level)),
                "{g:?} twice"
            );
        }
        for class in k2.form_grant_classes {
            assert!(k2.force_user_classes.contains(class));
        }
    }

    /// The skill, effect, power and deflection numbers differ by game.
    #[test]
    fn the_character_rules_differ_by_game() {
        let (k1, k2) = (GameId::K1.traits(), GameId::K2.traits());
        assert!(k1.skill_points_halved && !k2.skill_points_halved);
        assert!(!k1.class_skills_of_any_class && k2.class_skills_of_any_class);
        assert!(k1.class_skill_feats.is_empty() && k2.class_skill_feats.len() == 7);
        assert_eq!(k1.effect_caps.save, EffectCap::net(20));
        assert_eq!(k2.effect_caps.save, EffectCap::sides(60, 60));
        assert!(k1.effect_caps.damage.is_none() && k2.effect_caps.damage.is_some());
        assert!(!k1.evasion_voids_damage && k2.evasion_voids_damage);
        assert!(!k1.survival_raises_saves && k2.survival_raises_saves);
        assert_eq!(
            (k1.force_focus_dc, k2.force_focus_dc),
            ([1, 2, 4], [2, 3, 4])
        );
        assert_eq!((k1.force_scream_dc, k2.force_scream_dc), (0, 5));
        assert_eq!(
            (k1.save_dc_without_creature, k2.save_dc_without_creature),
            (10, 14)
        );
        assert!(!k1.deflection_weighs_weapon_and_feats && k2.deflection_weighs_weapon_and_feats);
        assert!(k1.wookiee_toughness_tiers.is_empty() && k2.wookiee_toughness_tiers.len() == 2);
        assert!(!k1.mine_feats && k2.mine_feats);
        assert!(!k1.grass_has_own_colour && k2.grass_has_own_colour);
        assert!(k1.damage_cut_feats.is_empty() && k2.damage_cut_feats.len() == 6);
        assert_eq!((k1.toughness_percent, k2.toughness_percent), (0, 10));
        assert!(!k1.resistance_after_feats && k2.resistance_after_feats);
        assert!(!k1.combat.prestige_damage_feats && k2.combat.prestige_damage_feats);
        assert!(!k1.combat.unarmed_feats && k2.combat.unarmed_feats);
        assert!(!k1.sight_reads_posture && k2.sight_reads_posture);
        assert!(!k1.pazaak.special_cards && k2.pazaak.special_cards);
        assert!(!k1.pazaak.full_table_wins && k2.pazaak.full_table_wins);
        assert!(!k1.pazaak.player_stands_when_ahead && k2.pazaak.player_stands_when_ahead);
        assert_eq!(
            (k1.pazaak.random_deck_rows, k2.pazaak.random_deck_rows),
            (Some(4), None)
        );
        assert_eq!(
            (k1.pazaak.tutorial_card_below, k2.pazaak.tutorial_card_below),
            (None, Some(13))
        );
    }

    #[test]
    fn a_tutorial_window_is_a_name_in_the_first_game_and_a_row_in_the_second() {
        let (k1, k2) = (GameId::K1.traits().tutorial, GameId::K2.traits().tutorial);
        assert_eq!(k1.windows.map(<[_]>::len), Some(3));
        assert_eq!(k1.message_column, "message");
        assert_eq!(k2.windows, None);
        assert_eq!(k2.message_column, "message_pc");
    }

    #[test]
    fn the_creation_classes_differ_by_game() {
        let (k1, k2) = (GameId::K1.traits(), GameId::K2.traits());
        assert_eq!(k1.creation_class_labels, ["soldier", "scout", "scoundrel"]);
        assert_eq!(k1.default_player_class_label, "scout");
        assert_eq!(
            k2.creation_class_labels,
            ["jediguardian", "jediconsular", "jedisentinel"]
        );
        for g in GameId::ALL {
            let t = g.traits();
            assert!(
                t.creation_class_labels
                    .contains(&t.default_player_class_label)
            );
        }
    }
}
