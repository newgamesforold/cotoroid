// SPDX-License-Identifier: GPL-3.0-or-later

//! Routines whose behaviour `nwscript.nss` states plainly and for which the
//! core already has the machinery (K2ROUTINES, `specs/games.md` "Routines of
//! one game only"). Most are KotOR II's; four (`GetModuleName`,
//! `GetGameDifficulty`, `GetItemHasItemProperty`, `FaceObjectAwayFromObject`)
//! are declared by KotOR I too and were unbound there as well.
//!
//! All of them are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)): a profile whose
//! `nwscript.nss` does not declare one leaves its handler unbound, and the
//! shared synthetic file declares none of them. What a routine does that the
//! routine's comment leaves open is marked `PROVISIONAL` and is
//! listed in `specs/games.md`.
//!
//! Nothing here names a module, tag, resref or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId, Vector};
use cotoroid_protocol::{EntityId, EntityKind, Gait, Position, ScriptHook, ScriptObject};

use super::objects;
use super::routines::{quantise, state, undeclared, vec_of};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Object as O, String as S, Vector as V, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes; the four of KotOR I are the same
/// there).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetPartyLeader", O, &[], get_party_leader),
    ("GetIsPartyLeader", I, &[O], get_is_party_leader),
    (
        "IncrementGlobalNumber",
        Void,
        &[S, I],
        increment_global_number,
    ),
    (
        "DecrementGlobalNumber",
        Void,
        &[S, I],
        decrement_global_number,
    ),
    ("GetModuleName", S, &[], get_module_name),
    ("GetIsXBox", I, &[], get_is_xbox),
    ("GetFeatAcquired", I, &[I, O], get_feat_acquired),
    ("GetSpellAcquired", I, &[I, O], get_spell_acquired),
    ("GrantFeat", Void, &[I, O], grant_feat),
    ("GrantSpell", Void, &[I, O], grant_spell),
    ("IsStealthed", I, &[O], is_stealthed),
    ("IsRunning", I, &[O], is_running),
    ("HasLineOfSight", I, &[V, V, O, O], has_line_of_sight),
    ("GetSkillRankBase", I, &[I, O], get_skill_rank_base),
    (
        "AdjustCreatureSkills",
        Void,
        &[O, I, I],
        adjust_creature_skills,
    ),
    (
        "ModifyFortitudeSavingThrowBase",
        Void,
        &[O, I],
        modify_fortitude_base,
    ),
    (
        "ModifyReflexSavingThrowBase",
        Void,
        &[O, I],
        modify_reflex_base,
    ),
    ("ModifyWillSavingThrowBase", Void, &[O, I], modify_will_base),
    ("GetObjectPersonalSpace", F, &[O], get_object_personal_space),
    ("GetRandomDestination", V, &[O, I], get_random_destination),
    (
        "GetCombatActionsPending",
        I,
        &[O],
        get_combat_actions_pending,
    ),
    (
        "GetIsPlayerMadeCharacter",
        I,
        &[O],
        get_is_player_made_character,
    ),
    ("GetGameDifficulty", I, &[], get_game_difficulty),
    (
        "GetItemHasItemProperty",
        I,
        &[O, I],
        get_item_has_item_property,
    ),
    (
        "FaceObjectAwayFromObject",
        Void,
        &[O, O],
        face_object_away_from_object,
    ),
    ("RemoveHeartbeat", Void, &[O], remove_heartbeat),
    ("SetFadeUntilScript", Void, &[], set_fade_until_script),
    ("DisableHealthRegen", Void, &[I], disable_health_regen),
];

// ---- argument helpers ---------------------------------------------------------

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn raw_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn vector(c: &ActionCall<'_>, i: usize) -> Vector {
    match c.args.get(i) {
        Some(HostValue::Vector(v)) => *v,
        _ => Vector::default(),
    }
}

fn name_arg(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// The live entity an argument names.
fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(raw_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// The live entity that has a creature sheet.
fn creature(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    entity(w, c, i).filter(|e| w.sheet(*e).is_some())
}

fn flag(v: bool) -> HostValue {
    HostValue::Int(i32::from(v))
}

fn object_value(e: Option<EntityId>) -> HostValue {
    HostValue::Object(e.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

// ---- the party -------------------------------------------------------------------

/// The creature the player is controlling: the party leader, else the
/// player (as `GetIsPC` reads it).
fn leader_of(w: &World) -> Option<EntityId> {
    w.control().leader().or_else(|| w.player())
}

/// `GetPartyLeader()`: the creature the player controls; `OBJECT_INVALID`
/// where there is none. (The comment's "not correct during area loading" is
/// the original's own limit; the core answers from the party table at any
/// time.)
fn get_party_leader(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(object_value(leader_of(w)))
}

/// `GetIsPartyLeader(oCharacter)`: whether it is that creature.
fn get_is_party_leader(w: &mut World, c: ActionCall<'_>) -> R {
    let who = entity(w, &c, 0);
    let arrives = super::routines::arrives_as_player(w, who.map(ScriptObject::Entity));
    Ok(flag(who.is_some() && (who == leader_of(w) || arrives)))
}

// ---- globals ----------------------------------------------------------------------

/// `IncrementGlobalNumber` and `DecrementGlobalNumber`: the number moves by
/// `sign * amount`. The routines' comments: "will fail with a warning if the
/// final amount" leaves `-128..=127`; a failed call leaves the global as it
/// was (counted `global_number_out_of_range`). A name the catalog does not
/// declare is an undeclared access, as for `SetGlobalNumber`.
fn adjust_global_number(w: &mut World, c: &ActionCall<'_>, sign: i64) -> R {
    let name = name_arg(c, 0);
    let amount = i64::from(int(c, 1));
    let s = state(w)?;
    let Some(current) = s.globals.numbers.get(&name).copied() else {
        undeclared(s, &name);
        return Ok(HostValue::Void);
    };
    let next = i64::from(current) + sign * amount;
    match i8::try_from(next) {
        Ok(v) => {
            s.globals.numbers.insert(name, v);
        }
        Err(_) => w.presentation.stats.bump("global_number_out_of_range"),
    }
    Ok(HostValue::Void)
}

fn increment_global_number(w: &mut World, c: ActionCall<'_>) -> R {
    adjust_global_number(w, &c, 1)
}

fn decrement_global_number(w: &mut World, c: ActionCall<'_>) -> R {
    adjust_global_number(w, &c, -1)
}

// ---- the module and the build -----------------------------------------------------

/// `GetModuleName()`: the text of the module's `Mod_Name`; the empty string
/// where it has none ("if there is no entry for the language ... an empty
/// string"). KotOR II's modules carry a talk-table reference whose text is the
/// module's code in capitals, and its scripts compare with that. PROVISIONAL
/// The language of the server is the talk table's.
fn get_module_name(w: &mut World, _c: ActionCall<'_>) -> R {
    let name = w.module_display_name().unwrap_or_default();
    Ok(HostValue::String(name.as_str().into()))
}

/// `GetIsXBox()`: `FALSE`, this is the PC build.
fn get_is_xbox(_w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(flag(false))
}

/// `GetGameDifficulty()`: the player's difficulty setting as a
/// `GAME_DIFFICULTY_*` value. PROVISIONAL: the three
/// settings take `EASY`, `NORMAL` and `DIFFICULT`; `VERY_EASY` and
/// `CORE_RULES` are never answered.
fn get_game_difficulty(w: &mut World, _c: ActionCall<'_>) -> R {
    use cotoroid_protocol::Difficulty;
    let (name, fallback) = match w.settings.difficulty {
        Difficulty::Easy => ("GAME_DIFFICULTY_EASY", 1),
        Difficulty::Difficult => ("GAME_DIFFICULTY_DIFFICULT", 4),
        _ => ("GAME_DIFFICULTY_NORMAL", 2),
    };
    Ok(HostValue::Int(w.script_constant(name, fallback)))
}

/// `GetIsPlayerMadeCharacter(oidCharacter)`: whether it is the character the
/// player made, not whichever companion is switched to
/// ([`World::is_player_made`]).
fn get_is_player_made_character(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(flag(
        entity(w, &c, 0).is_some_and(|who| w.is_player_made(who)),
    ))
}

// ---- feats, powers, skills ----------------------------------------------------------

/// `GetFeatAcquired(nFeat, oCreature)`: the feat is on the sheet, usable now
/// or not (`GetHasFeat` reads the same list).
fn get_feat_acquired(w: &mut World, c: ActionCall<'_>) -> R {
    let feat = int(&c, 0);
    Ok(flag(
        creature(w, &c, 1).is_some_and(|e| w.has_feat(e, feat)),
    ))
}

/// `GetSpellAcquired(nSpell, oCreature)`: the Force power is known, whatever
/// the Force points ("even if they can't use it right now").
fn get_spell_acquired(w: &mut World, c: ActionCall<'_>) -> R {
    let spell = int(&c, 0);
    Ok(flag(
        creature(w, &c, 1).is_some_and(|e| w.knows_spell(e, spell)),
    ))
}

/// `GrantFeat(nFeat, oCreature)`: the feat joins the sheet's list, without
/// repeats and "without regard for prerequisites". A negative row or a
/// target without a sheet is refused (counted `grant_refused`).
fn grant_feat(w: &mut World, c: ActionCall<'_>) -> R {
    let feat = int(&c, 0);
    let target = creature(w, &c, 1).filter(|_| feat >= 0);
    match target.and_then(|e| w.sheet_mut(e)) {
        Some(s) => {
            if !s.progression.feats.contains(&feat) {
                s.progression.feats.push(feat);
            }
        }
        None => w.presentation.stats.bump("grant_refused"),
    }
    Ok(HostValue::Void)
}

/// `GrantSpell(nSpell, oCreature)`: the Force power joins the known list,
/// without repeats ([`World::learn_power`]).
fn grant_spell(w: &mut World, c: ActionCall<'_>) -> R {
    let spell = int(&c, 0);
    let target = creature(w, &c, 1).filter(|_| spell >= 0);
    match target {
        Some(e) => {
            w.learn_power(e, spell);
        }
        None => w.presentation.stats.bump("grant_refused"),
    }
    Ok(HostValue::Void)
}

/// `GetSkillRankBase(nSkill, oObject)`: the ranks bought in the skill, with
/// no ability modifier, effect or item, held to a signed byte; 0 for a skill
/// the table lacks and for anything that is not a creature.
fn get_skill_rank_base(w: &mut World, c: ActionCall<'_>) -> R {
    let skill = int(&c, 0);
    let ranks = creature(w, &c, 1)
        .filter(|_| skill_row(w, skill).is_some())
        .and_then(|e| w.sheet(e))
        .map_or(0, |s| s.progression.ranks(skill));
    Ok(HostValue::Int(ranks.clamp(-128, 127)))
}

/// The most skill rows of a world with no rules tables.
const MAX_SKILL_ROWS: usize = 64;

/// The row of a skill the skills table has.
fn skill_row(w: &World, skill: i32) -> Option<usize> {
    let rows = w.rules().map_or(MAX_SKILL_ROWS, |r| r.skills.len());
    usize::try_from(skill).ok().filter(|i| *i < rows)
}

/// A base value as the byte it is stored in: it wraps, it is not held to a
/// bound.
pub(super) fn byte(v: i32) -> i32 {
    v.rem_euclid(256)
}

/// `AdjustCreatureSkills(oObject, nSkill, nAmount)`: the base ranks in the
/// skill move by `nAmount` and are kept as a byte; unspent
/// skill points stay.
fn adjust_creature_skills(w: &mut World, c: ActionCall<'_>) -> R {
    let skill = int(&c, 1);
    let amount = int(&c, 2);
    let done = match (creature(w, &c, 0), skill_row(w, skill)) {
        (Some(e), Some(i)) => w.sheet_mut(e).is_some_and(|s| {
            let ranks = &mut s.progression.skills;
            if ranks.len() <= i {
                ranks.resize(i + 1, 0);
            }
            ranks[i] = byte(ranks[i].wrapping_add(amount));
            true
        }),
        _ => false,
    };
    if !done {
        w.presentation.stats.bump("adjust_skill_refused");
    }
    Ok(HostValue::Void)
}

/// `Modify{Fortitude,Reflex,Will}SavingThrowBase(aObject, aModValue)`: the
/// creature's own bonus to the saving throw (`fortbonus`, `refbonus`,
/// `willbonus`), which the derived value adds to the class table's, moves by
/// `aModValue` in signed byte arithmetic.
fn modify_save_base(w: &mut World, c: &ActionCall<'_>, which: usize) -> R {
    let by = int(c, 1);
    match creature(w, c, 0).and_then(|e| w.sheet_mut(e)) {
        Some(s) => {
            let v = &mut s.progression.save_bonuses[which];
            *v = byte(v.wrapping_add(by).wrapping_add(128)) - 128;
        }
        None => w.presentation.stats.bump("modify_save_refused"),
    }
    Ok(HostValue::Void)
}

fn modify_fortitude_base(w: &mut World, c: ActionCall<'_>) -> R {
    modify_save_base(w, &c, 0)
}

fn modify_reflex_base(w: &mut World, c: ActionCall<'_>) -> R {
    modify_save_base(w, &c, 1)
}

fn modify_will_base(w: &mut World, c: ActionCall<'_>) -> R {
    modify_save_base(w, &c, 2)
}

// ---- creature state ------------------------------------------------------------------

/// `IsStealthed(oCreature)`: in stealth mode; 0 for anything else.
fn is_stealthed(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(flag(creature(w, &c, 0).is_some_and(|e| w.is_stealthed(e))))
}

/// `IsRunning(oCreature)`: "0 walk or standing, 1 is running": it is moving
/// at the run gait now.
fn is_running(w: &mut World, c: ActionCall<'_>) -> R {
    let running = entity(w, &c, 0)
        .and_then(|e| w.entities.get(&e))
        .is_some_and(|e| e.locomotion.gait() == Some(Gait::Run));
    Ok(flag(running))
}

/// `GetCombatActionsPending(oCreature)`: the creature has an action on its
/// queue, or an order of the player waits for it
/// (ADR-0047).
fn get_combat_actions_pending(w: &mut World, c: ActionCall<'_>) -> R {
    let pending = creature(w, &c, 0).is_some_and(|e| {
        w.combat.orders.get(&e).is_some_and(|q| !q.is_empty())
            || w.script
                .as_deref()
                .and_then(|s| s.obj(ScriptObject::Entity(e)))
                .is_some_and(|o| !o.actions.is_empty())
    });
    Ok(flag(pending))
}

/// `GetObjectPersonalSpace(aObject)`: a creature's personal space in metres
/// ([`World::personal_space_mm`]); 0.0 for any other object or where there is
/// no row.
fn get_object_personal_space(w: &mut World, c: ActionCall<'_>) -> R {
    let mm = creature(w, &c, 0).map_or(0, |e| w.personal_space_mm(e));
    Ok(HostValue::Float((mm as f64 / 1000.0) as f32))
}

/// `GetRandomDestination(oCreature, rangeLimit)`: a point within `rangeLimit`
/// metres either way of the creature, on walkable ground
/// ([`World::random_destination`]). Where none is found, or with no range, the
/// creature's own position; the zero vector for no creature.
fn get_random_destination(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(e) = entity(w, &c, 0) else {
        return Ok(vec_of(Position::new(0, 0, 0)));
    };
    let range = int(&c, 1);
    let here = w
        .entities
        .get(&e)
        .map_or(Position::new(0, 0, 0), |x| x.position);
    let dest = if range > 0 {
        w.random_destination(e, range)
    } else {
        None
    };
    Ok(vec_of(dest.unwrap_or(here)))
}

/// `HasLineOfSight(vSource, vTarget, oSource, oTarget)`: whether the sight
/// rule (ADR-0024: no wall or closed door between the eye points) is clear
/// between the two points; the two objects, when given, do not block
/// themselves (a door at either end). A world without a sight index has
/// nothing to block: `TRUE`.
fn has_line_of_sight(w: &mut World, c: ActionCall<'_>) -> R {
    let from = quantise(vector(&c, 0));
    let to = quantise(vector(&c, 1));
    let ignore: Vec<EntityId> = [2, 3].iter().filter_map(|i| entity(w, &c, *i)).collect();
    Ok(flag(
        w.line_of_sight_ignoring(from, to, &ignore).unwrap_or(true),
    ))
}

// ---- items ---------------------------------------------------------------------------

/// `GetItemHasItemProperty(oItem, nProperty)`: the item carries a property of
/// that `ITEM_PROPERTY_*` (a row of `itempropdef.2da`); `FALSE` for what is not
/// an item.
fn get_item_has_item_property(w: &mut World, c: ActionCall<'_>) -> R {
    let property = int(&c, 1);
    let has = objects::decode_item(raw_object(&c, 0))
        .and_then(|id| w.item(id))
        .is_some_and(|i| w.carried_props(i).any(|p| p.name == property));
    Ok(flag(has))
}

// ---- objects and presentation ----------------------------------------------------------

/// `FaceObjectAwayFromObject(oFacer, oObjectToFaceAwayFrom)`: at once, as
/// `SetFacingPoint` does, the facer turns to the direction from the other to
/// itself; unchanged when they stand on the same spot.
fn face_object_away_from_object(w: &mut World, c: ActionCall<'_>) -> R {
    let (Some(facer), Some(other)) = (entity(w, &c, 0), entity(w, &c, 1)) else {
        return Ok(HostValue::Void);
    };
    let Some(from) = w.entities.get(&other).map(|e| e.position) else {
        return Ok(HostValue::Void);
    };
    if let Some(e) = w.entities.get_mut(&facer)
        && let Some(f) = crate::angle::facing_from_direction(
            e.position.x_mm - from.x_mm,
            e.position.y_mm - from.y_mm,
        )
    {
        e.facing = f;
    }
    Ok(HostValue::Void)
}

/// `RemoveHeartbeat(oPlaceable)`: the placeable's heartbeat script is taken
/// off it, so it stops running (its hook map is saved with the script state).
/// Only a placeable is touched; anything else is refused (counted
/// `remove_heartbeat_refused`).
fn remove_heartbeat(w: &mut World, c: ActionCall<'_>) -> R {
    let target = entity(w, &c, 0).filter(|e| {
        w.entities
            .get(e)
            .is_some_and(|x| x.kind == EntityKind::Placeable)
    });
    let removed = target.and_then(|e| {
        w.script
            .as_deref_mut()
            .and_then(|s| s.obj_mut(ScriptObject::Entity(e)))
            .map(|o| o.hooks.remove(&ScriptHook::Heartbeat))
    });
    if removed.is_none() {
        w.presentation.stats.bump("remove_heartbeat_refused");
    }
    Ok(HostValue::Void)
}

/// `DisableHealthRegen(nFlag)`: while set (non-zero) the table's hit-point
/// recovery stops for every creature; 0 resumes it. A world flag, saved.
/// PROVISIONAL: the original's scope (the caller, the
/// party or the world) is not stated.
fn disable_health_regen(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_health_regen_disabled(int(&c, 0) != 0);
    Ok(HostValue::Void)
}

/// `SetFadeUntilScript()`: see [`World::fade_until_script`].
fn set_fade_until_script(w: &mut World, _c: ActionCall<'_>) -> R {
    w.fade_until_script();
    Ok(HostValue::Void)
}

impl World {
    /// A creature's personal space in millimetres, as `GetObjectPersonalSpace`
    /// answers it: `creperspace` of its appearance; 0 for
    /// anything that is not a creature with a sheet, for a row without a value
    /// and without rules tables.
    #[must_use]
    pub fn personal_space_mm(&self, id: EntityId) -> i64 {
        self.sheet(id)
            .zip(self.rules())
            .and_then(|(s, rules)| {
                let row = cotoroid_rules::AppearanceId::from_cell(s.appearance)?;
                rules.appearances.get(row)?.creature_per_space_x1000
            })
            .map_or(0, i64::from)
    }
}
