// SPDX-License-Identifier: GPL-3.0-or-later

//! The routines the content's combat AI calls (ADR-0022 amendment 1,
//! `specs/combat.md` section 11), bound by name and signature with the
//! core's other world routines (registered from `routines.rs`).
//!
//! * **Talents**: `GetCreatureHasTalent`, `GetCreatureTalentBest`,
//!   `GetCreatureTalentRandom`, `GetCategoryFromTalent`, `GetHasSpell`,
//!   `ActionUseTalentOnObject`, `ActionUseTalentAtLocation`,
//!   `ActionUseFeat`. A talent is the record the world-free constructors
//!   make (`TalentSpell`, `TalentFeat`); what it means comes from
//!   `feat.2da` and `spells.2da`. A Force power talent is cast (ADR-0028,
//!   `crate::powers`).
//! * **Styles and state**: `Get/SetNPCAIStyle`, `Get/SetPartyAIStyle`,
//!   `GetUserActionsPending`, `GetCurrentAction`, `GetIsDebilitated`,
//!   `GetAttemptedSpellTarget`, `CancelCombat`, `GetName`.
//! * **Shouts**: `SetListening`, `GetIsListening`, `SetListenPattern`,
//!   `SpeakString`, `TestStringAgainstPattern`. A creature's combat script
//!   speaks a coded string; the listeners in reach whose pattern matches get
//!   their conversation hook with the pattern's number
//!   (`GetListenPatternNumber`).
//!
//! Nothing here names a module, tag, resref or feat of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::actions::{StructRecord, StructStore as _};
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId,
    ScriptString,
};
use cotoroid_protocol::{EntityId, EntityKind, ScriptHook, ScriptObject};

use super::objects;
use super::state::{Action, EventData, Job};
use crate::ai::{
    SPEECH_SHOUT_RANGE_MM, SPEECH_SILENT_SHOUT_RANGE_MM, SPEECH_SILENT_TALK_NEAR_MM,
    SPEECH_SILENT_TALK_RANGE_MM, SPEECH_TALK_RANGE_MM, SPEECH_WHISPER_RANGE_MM, TalentKind,
    TalentMeta, category_matches, pattern_matches,
};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Location as L, Object as O, String as S, Talent as T, Void};

/// `(name, return type, parameter types, handler)` of every AI routine
/// (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetCreatureHasTalent", I, &[T, O], get_creature_has_talent),
    (
        "GetCreatureTalentBest",
        T,
        &[I, I, O, I, I, I],
        get_creature_talent_best,
    ),
    (
        "GetCreatureTalentRandom",
        T,
        &[I, O, I],
        get_creature_talent_random,
    ),
    ("GetCategoryFromTalent", I, &[T], get_category_from_talent),
    ("GetHasSpell", I, &[I, O], get_has_spell),
    (
        "ActionUseTalentOnObject",
        Void,
        &[T, O],
        action_use_talent_on_object,
    ),
    (
        "ActionUseTalentAtLocation",
        Void,
        &[T, L],
        action_use_talent_at_location,
    ),
    ("ActionUseFeat", Void, &[I, O], action_use_feat),
    (
        "GetAttemptedSpellTarget",
        O,
        &[],
        get_attempted_spell_target,
    ),
    ("GetNPCAIStyle", I, &[O], get_npc_ai_style),
    ("SetNPCAIStyle", Void, &[O, I], set_npc_ai_style),
    ("GetPartyAIStyle", I, &[], get_party_ai_style),
    ("SetPartyAIStyle", Void, &[I], set_party_ai_style),
    ("GetUserActionsPending", I, &[], get_user_actions_pending),
    ("GetCurrentAction", I, &[O], get_current_action),
    ("GetIsDebilitated", I, &[O], get_is_debilitated),
    ("CancelCombat", Void, &[O], cancel_combat),
    ("GetName", S, &[O], get_name),
    ("SetListening", Void, &[O, I], set_listening),
    ("GetIsListening", I, &[O], get_is_listening),
    ("SetListenPattern", Void, &[O, S, I], set_listen_pattern),
    ("SpeakString", Void, &[S, I], speak_string),
    (
        "TestStringAgainstPattern",
        I,
        &[S, S],
        test_string_against_pattern,
    ),
];

// ---- helpers --------------------------------------------------------------------

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_string(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).into_owned(),
        _ => String::new(),
    }
}

fn live_entity(w: &World, id: ObjectId) -> Option<EntityId> {
    match objects::decode(id) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    objects::decode(c.context.caller).filter(|o| w.object_exists(*o))
}

fn caller_entity(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match caller(w, c) {
        Some(ScriptObject::Entity(e)) => Some(e),
        _ => None,
    }
}

fn count(map: &mut std::collections::BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

/// The kind and row of the talent in argument `i`.
fn talent_arg(w: &World, c: &ActionCall<'_>, i: usize) -> Option<(TalentKind, i32)> {
    let Some(HostValue::Engine(EngineType::Talent, h)) = c.args.get(i) else {
        return None;
    };
    let record = w.env.structs.get(EngineType::Talent, *h)?;
    let kind = TalentKind::from_constructor(&record.constructor)?;
    match record.args.first() {
        Some(HostValue::Int(id)) => Some((kind, *id)),
        _ => None,
    }
}

/// The item an item talent in argument `i` carries (a search's result);
/// `None` for a talent a constructor built by row.
fn talent_item(w: &World, c: &ActionCall<'_>, i: usize) -> Option<cotoroid_protocol::ItemId> {
    let Some(HostValue::Engine(EngineType::Talent, h)) = c.args.get(i) else {
        return None;
    };
    match w.env.structs.get(EngineType::Talent, *h)?.args.get(1) {
        Some(HostValue::Int(raw)) => u32::try_from(*raw).ok().map(cotoroid_protocol::ItemId),
        _ => None,
    }
}

/// Whether the selector supplied the talent in argument `i` from the
/// creature's special-ability list.
fn talent_special(w: &World, c: &ActionCall<'_>, i: usize) -> bool {
    let Some(HostValue::Engine(EngineType::Talent, h)) = c.args.get(i) else {
        return false;
    };
    w.env
        .structs
        .get(EngineType::Talent, *h)
        .is_some_and(|r| matches!(r.args.get(2), Some(HostValue::Int(1))))
}

/// A new talent value, or the invalid talent if the structure store is
/// full. An item talent keeps its item as a second argument, after the
/// row the constructors and `GetIdFromTalent` read.
fn make_talent(
    w: &mut World,
    kind: TalentKind,
    id: i32,
    item: Option<cotoroid_protocol::ItemId>,
    special: bool,
) -> HostValue {
    let mut args = vec![HostValue::Int(id)];
    let raw = item.and_then(|it| i32::try_from(it.0).ok());
    if let Some(raw) = raw {
        args.push(HostValue::Int(raw));
    }
    if special {
        // Supplied by the selector from the special-ability
        // list: a third argument after a no-item placeholder. Left out
        // otherwise, so no other talent changes shape.
        if raw.is_none() {
            args.push(HostValue::Int(-1));
        }
        args.push(HostValue::Int(1));
    }
    let handle = w.env.structs.create_with_spell(
        StructRecord {
            ty: EngineType::Talent,
            constructor: kind.constructor().to_owned(),
            args,
        },
        -1,
    );
    HostValue::Engine(EngineType::Talent, handle.unwrap_or(EngineHandle::EMPTY))
}

fn invalid_talent() -> HostValue {
    HostValue::Engine(EngineType::Talent, EngineHandle::EMPTY)
}

fn yes(v: bool) -> R {
    Ok(HostValue::Int(i32::from(v)))
}

// ---- the talent search -----------------------------------------------------------

/// What a talent search asks for.
struct Search {
    category: i32,
    /// `(type, id)` excluded; id `None` excludes every talent of the type.
    exclude: Option<(i32, Option<i32>)>,
}

impl Search {
    fn excludes(&self, kind: TalentKind, id: i32) -> bool {
        self.exclude.is_some_and(|(ty, excluded_id)| {
            kind.type_number() == ty && excluded_id.is_none_or(|x| x == id)
        })
    }
}

/// Where the candidates of a search come from: the feats, or
/// one of the three sources of power talents, tried in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Feats,
    SpecialAbilities,
    ClassPowers,
    Items,
}

/// One candidate talent: kind, row, the tables' data, and the item that
/// carries it (an item talent).
#[derive(Debug, Clone, Copy)]
struct Candidate {
    kind: TalentKind,
    id: i32,
    meta: TalentMeta,
    item: Option<cotoroid_protocol::ItemId>,
    /// Supplied from the special-ability list.
    special: bool,
}

/// The eligible feats of `creature`: the feats it has, in the
/// sheet's list order, whose category matches.
fn feat_candidates(w: &World, creature: EntityId, s: &Search) -> Vec<Candidate> {
    let feats: Vec<i32> = w
        .sheet(creature)
        .map(|s| s.progression.feats.clone())
        .unwrap_or_default();
    feats
        .into_iter()
        .filter_map(|id| {
            let meta = w.talent_meta(TalentKind::Feat, id)?;
            (category_matches(meta.category, s.category) && !s.excludes(TalentKind::Feat, id))
                .then_some(Candidate {
                    kind: TalentKind::Feat,
                    id,
                    meta,
                    item: None,
                    special: false,
                })
        })
        .collect()
}

/// The power candidates of one source.
///
/// - Special abilities: owned only with a class that is not a Jedi class;
///   a power whose `exclusion` cell is nonzero is left out.
/// - Class powers: the powers the creature knows, in list order, that it
///   can pay for now (a power it cannot pay for is counted).
/// - Items: the worn items' powers (with a class that is not a Jedi class,
///   and only those whose `exclusion` cell is 0), then the carried
///   unwearable items' powers (neither test), one candidate per item.
fn power_candidates(
    w: &mut World,
    creature: EntityId,
    s: &Search,
    source: Source,
) -> Vec<Candidate> {
    let matches = |w: &World, id: i32| -> Option<TalentMeta> {
        let meta = w.talent_meta(TalentKind::Spell, id)?;
        (category_matches(meta.category, s.category) && !s.excludes(TalentKind::Spell, id))
            .then_some(meta)
    };
    let plain = |id: i32, meta: TalentMeta| Candidate {
        kind: TalentKind::Spell,
        id,
        meta,
        item: None,
        special: false,
    };
    match source {
        Source::Feats => Vec::new(),
        Source::SpecialAbilities => {
            if !w.has_non_jedi_class(creature) {
                return Vec::new();
            }
            w.special_abilities(creature)
                .into_iter()
                .filter_map(|id| {
                    let meta = matches(w, id)?;
                    (meta.exclusion == 0).then(|| Candidate {
                        special: true,
                        ..plain(id, meta)
                    })
                })
                .collect()
        }
        Source::ClassPowers => {
            let powers: Vec<i32> = w
                .sheet(creature)
                .map(|s| s.progression.powers.clone())
                .unwrap_or_default();
            let mut out = Vec::new();
            let mut unaffordable = 0;
            for id in powers {
                let Some(meta) = matches(w, id) else {
                    continue;
                };
                if !w.can_afford(creature, id) {
                    unaffordable += 1;
                    continue;
                }
                out.push(plain(id, meta));
            }
            w.power_stats_mut().unaffordable_skipped += unaffordable;
            out
        }
        Source::Items => {
            let owner = w.has_non_jedi_class(creature);
            w.item_talents(creature)
                .into_iter()
                .filter_map(|t| {
                    let meta = matches(w, t.spell)?;
                    if t.worn && (!owner || meta.exclusion != 0) {
                        return None;
                    }
                    Some(Candidate {
                        kind: TalentKind::Spell,
                        id: t.spell,
                        meta,
                        item: Some(t.item),
                        special: false,
                    })
                })
                .collect()
        }
    }
}

/// The pool a search draws from: a fair coin picks the powers or
/// the feats to try first, and the other family is tried when the first
/// has nothing. Within the powers the first source with any candidate
/// supplies the whole pool. The coin is drawn for every search of a
/// creature.
fn pool(w: &mut World, creature: EntityId, s: &Search) -> (Source, Vec<Candidate>) {
    let powers_first = cotoroid_ncs::actions::ActionEnv::rng(w).below(2) == 0;
    let powers = |w: &mut World| {
        for source in [Source::SpecialAbilities, Source::ClassPowers, Source::Items] {
            let list = power_candidates(w, creature, s, source);
            if !list.is_empty() {
                return (source, list);
            }
        }
        (Source::ClassPowers, Vec::new())
    };
    let feats = |w: &mut World| (Source::Feats, feat_candidates(w, creature, s));
    let first = if powers_first { powers(w) } else { feats(w) };
    if !first.1.is_empty() {
        return first;
    }
    if powers_first { feats(w) } else { powers(w) }
}

/// A uniform draw from `list` on the scripts' stream; `None` when empty
/// (no draw).
fn draw(w: &mut World, list: &[Candidate]) -> Option<Candidate> {
    if list.is_empty() {
        return None;
    }
    let n = u32::try_from(list.len()).unwrap_or(u32::MAX);
    let pick = cotoroid_ncs::actions::ActionEnv::rng(w).below(n) as usize;
    list.get(pick.min(list.len() - 1)).copied()
}

/// The best of a pool: from the class powers the last in list
/// order; from the feats the highest `maxcr`, first of equals;
/// from special abilities and items the highest `maxcr`, drawn uniformly
/// among equals.
fn best_of(w: &mut World, source: Source, list: &[Candidate]) -> Option<Candidate> {
    match source {
        Source::ClassPowers => list.last().copied(),
        Source::Feats => list
            .iter()
            .fold(None, |best: Option<Candidate>, c| match best {
                Some(b) if c.meta.max_cr <= b.meta.max_cr => Some(b),
                _ => Some(*c),
            }),
        Source::SpecialAbilities | Source::Items => {
            let top = list.iter().map(|c| c.meta.max_cr).max()?;
            let tied: Vec<Candidate> = list
                .iter()
                .copied()
                .filter(|c| c.meta.max_cr == top)
                .collect();
            if tied.len() == 1 {
                tied.first().copied()
            } else {
                draw(w, &tied)
            }
        }
    }
}

/// Common prologue of the two searches: counters and the creature.
fn begin_search(w: &mut World, creature: Option<EntityId>, category: i32, inclusion: i32) {
    let has_rules = w.rules.as_ref().is_some_and(|r| !r.feats.is_empty());
    let without = creature.is_none_or(|e| w.known_talents(e).is_none());
    let stats = &mut w.ai.stats;
    stats.searches += 1;
    *stats.categories_requested.entry(category).or_insert(0) += 1;
    if inclusion != 0 {
        stats.inclusion_ignored += 1;
    }
    if !has_rules {
        stats.rules_unavailable += 1;
    }
    if without {
        stats.searches_without_talents += 1;
    }
}

/// The talent value of a found candidate; an item talent carries its item
/// (using it activates that item).
fn found(w: &mut World, cand: Option<Candidate>) -> HostValue {
    match cand {
        Some(c) => {
            w.ai.stats.searches_found += 1;
            make_talent(w, c.kind, c.id, c.item, c.special)
        }
        None => invalid_talent(),
    }
}

/// `GetCreatureTalentBest(nCategory, nCRMax, oCreature, nInclusion,
/// nExcludeType, nExcludeId)`: the pool of
/// [`pool`] and its best by [`best_of`]. `nCRMax` is a flag, not a limit:
/// -1 makes the search a random one. The invalid talent when there is none.
fn get_creature_talent_best(w: &mut World, c: ActionCall<'_>) -> R {
    let category = arg_int(&c, 0);
    let ceiling = arg_int(&c, 1);
    let creature = live_entity(w, arg_object(&c, 2));
    begin_search(w, creature, category, arg_int(&c, 3));
    let exclude_type = arg_int(&c, 4);
    let all_of_type = w.script_constant("TALENT_EXCLUDE_ALL_OF_TYPE", -1);
    let exclude_id = arg_int(&c, 5);
    let search = Search {
        category,
        exclude: (exclude_type >= 0).then_some((
            exclude_type,
            (exclude_id != all_of_type).then_some(exclude_id),
        )),
    };
    if let Some(answer) = creature.and_then(|e| smart_search(w, e, &search)) {
        return Ok(found(w, answer));
    }
    let cand = creature.and_then(|e| {
        let (source, list) = pool(w, e, &search);
        if ceiling == -1 {
            draw(w, &list)
        } else {
            best_of(w, source, &list)
        }
    });
    Ok(found(w, cand))
}

/// Whether a candidate is a hostile talent: a power whose `hostilesetting`
/// is 1, or a feat with a category that is not put on oneself (an attack
/// feat).
fn hostile_candidate(w: &World, c: &Candidate) -> bool {
    match c.kind {
        TalentKind::Spell => w.power(c.id).is_some_and(|p| p.hostile),
        TalentKind::Feat => c.meta.category != 0 && !c.meta.target_self,
        TalentKind::Skill => false,
    }
}

/// (ADR-0056 phases 2 and 3) A talent search of a companion the party
/// tactician decides for ([`crate::ai::tactics::query_target`]): `Some(answer)`
/// when the tactician answers, `None` when the search goes on as with
/// Classic (no hostile in sight). (Decision 13) With Smart enemy tactics a
/// hostile creature's search is answered the same way, steps 3 and 4 only
/// (triage and buffs are the party's).
///
/// Of the candidates the search names (the feats, and the powers of all
/// three sources, with the search's category and exclusion), in this order:
///
/// 1. (phase 3) a non-hostile power that is the companion's triage heal
///    ([`crate::ai::support::triage`]);
/// 2. (phase 3) a non-hostile power that is its best buff
///    ([`crate::ai::support::best_buff`]), when worth more than
///    [`crate::ai::tactics::margin_over`] the hostile answer below (or a
///    plain attack, which is what the script falls back to);
/// 3. the attack feat with the best [`crate::ai::tactics::mode_score`] (first
///    of equals), unless the hostile power with the best
///    [`crate::ai::tactics::talent_value`] (first of equals) is worth more than
///    the margin over it;
/// 4. the invalid talent, so the script goes on to its next choice.
///
/// A heal or buff answered is noted with its target: the script's use of it
/// in this tick goes to that member, whatever the script aims it at
/// ([`World::take_smart_pick`]). Self feats are never answered. It draws
/// nothing: the coin between powers and feats and the draws among equals
/// are not taken, so a Smart search moves no random stream.
fn smart_search(w: &mut World, creature: EntityId, s: &Search) -> Option<Option<Candidate>> {
    use crate::ai::support::{SmartPick, best_buff, triage};
    use crate::ai::tactics::{TalentUse, margin_over, mode_score, talent_value_stored};
    let target = crate::ai::tactics::query_target(w, creature)?;
    let feats = feat_candidates(w, creature, s);
    let mut powers = Vec::new();
    for source in [Source::SpecialAbilities, Source::ClassPowers, Source::Items] {
        powers.extend(power_candidates(w, creature, s, source));
    }
    if feats.is_empty() && powers.is_empty() {
        return Some(None);
    }
    let use_of = |c: &Candidate| TalentUse {
        spell: c.id,
        item: c.item,
        special: c.special,
    };
    let friendly: Vec<Candidate> = powers
        .iter()
        .copied()
        .filter(|c| c.kind == TalentKind::Spell && !hostile_candidate(w, c))
        .collect();
    let allowed: Vec<TalentUse> = friendly.iter().map(use_of).collect();
    let answer_support = |w: &mut World, talent: TalentUse, at: EntityId| {
        let c = friendly.iter().copied().find(|c| use_of(c) == talent)?;
        let tick = w.now();
        w.ai.picks.insert(
            creature,
            SmartPick {
                tick,
                spell: talent.spell,
                target: at,
            },
        );
        w.ai.stats.tactics_talents_chosen += 1;
        Some(Some(c))
    };
    if !allowed.is_empty()
        && let Some(heal) = triage(w, creature, Some(&allowed), false)
        && let Some(answer) = answer_support(w, heal.talent, heal.target)
    {
        w.ai.stats.tactics_heals += 1;
        return Some(answer);
    }
    let mut best_feat: Option<(i64, Candidate)> = None;
    for c in feats.iter().filter(|c| hostile_candidate(w, c)) {
        let mode = w.mode_of_feat(c.id);
        let score = mode_score(w, creature, target, mode);
        if best_feat.is_none_or(|b| score > b.0) {
            best_feat = Some((score, *c));
        }
    }
    let mut best_power: Option<(i64, Candidate)> = None;
    let hostile_powers: Vec<Candidate> = powers
        .iter()
        .copied()
        .filter(|c| {
            hostile_candidate(w, c)
                && !crate::ai::tactics::kept_for_player(w, creature, c.id, c.item)
        })
        .collect();
    for c in &hostile_powers {
        if let Some(v) = talent_value_stored(w, creature, use_of(c), target)
            && best_power.is_none_or(|b| v > b.0)
        {
            best_power = Some((v, *c));
        }
    }
    let hostile = match (best_feat, best_power) {
        (Some(f), Some(p)) if p.0 > margin_over(f.0) => Some(p),
        (Some(f), _) => Some(f),
        (None, p) => p,
    };
    if !allowed.is_empty() {
        let base = hostile.map_or_else(|| mode_score(w, creature, target, None), |h| h.0);
        if let Some(buff) = best_buff(w, creature, Some(&allowed), target)
            && buff.value > margin_over(base)
            && let Some(answer) = answer_support(w, buff.talent, buff.target)
        {
            w.ai.stats.tactics_buffs += 1;
            return Some(answer);
        }
    }
    let answer = hostile.map(|h| h.1);
    // (ADR-0056 decision 11.8) A hostile power was valued against `target`:
    // the script's use of it in this tick goes there, not at a creature of
    // its own whose blast was never weighed.
    if let Some(c) = answer.filter(|c| c.kind == TalentKind::Spell) {
        let tick = w.now();
        w.ai.picks.insert(
            creature,
            SmartPick {
                tick,
                spell: c.id,
                target,
            },
        );
    }
    // (ADR-0056 decision 13) A hostile creature's search (Smart enemy
    // tactics) is counted apart from the party's.
    let enemy = !w.control().in_party(creature);
    let stats = &mut w.ai.stats;
    match (answer.is_some(), enemy) {
        (true, false) => stats.tactics_talents_chosen += 1,
        (false, false) => stats.tactics_talents_refused += 1,
        (true, true) => stats.enemy_tactics_talents_chosen += 1,
        (false, true) => stats.enemy_tactics_talents_refused += 1,
    }
    Some(answer)
}

/// `GetCreatureTalentRandom(nCategory, oCreature, nInclusion)`:
/// a uniform draw from the pool of [`pool`], on the scripts' random
/// stream; the invalid talent when there is none.
fn get_creature_talent_random(w: &mut World, c: ActionCall<'_>) -> R {
    let category = arg_int(&c, 0);
    let creature = live_entity(w, arg_object(&c, 1));
    begin_search(w, creature, category, arg_int(&c, 2));
    let search = Search {
        category,
        exclude: None,
    };
    if let Some(answer) = creature.and_then(|e| smart_search(w, e, &search)) {
        return Ok(found(w, answer));
    }
    let cand = creature.and_then(|e| {
        let (_, list) = pool(w, e, &search);
        draw(w, &list)
    });
    Ok(found(w, cand))
}

/// `GetCreatureHasTalent(tTalent, oCreature)`: the creature
/// has the feat; or, for a power, it knows the power and can pay for it
/// now, or (with a class that is not a Jedi class) has it as a special
/// ability or wears or carries an item that casts it. A skill talent is
/// not modelled: no.
fn get_creature_has_talent(w: &mut World, c: ActionCall<'_>) -> R {
    let talent = talent_arg(w, &c, 0);
    let creature = live_entity(w, arg_object(&c, 1));
    let answer = match (talent, creature) {
        (Some((TalentKind::Feat, id)), Some(e)) => w.knows_feat(e, id),
        (Some((TalentKind::Spell, id)), Some(e)) => {
            (w.knows_spell(e, id) && w.can_afford(e, id))
                || w.owns_special_ability(e, id)
                || w.owns_item_talent(e, id)
        }
        _ => false,
    };
    w.ai.stats.has_talent_calls += 1;
    w.ai.stats.has_talent_yes += u64::from(answer);
    yes(answer)
}

/// `GetCategoryFromTalent(tTalent)`: the `category` cell of its row; 0 for
/// the invalid talent, a skill, an unknown row or a blank cell.
fn get_category_from_talent(w: &mut World, c: ActionCall<'_>) -> R {
    let category = talent_arg(w, &c, 0)
        .and_then(|(kind, id)| w.talent_meta(kind, id))
        .map_or(0, |m| m.category);
    Ok(HostValue::Int(category))
}

/// `GetHasSpell(nSpell, oCreature)`: the creature knows the Force power and
/// its Force points reach the power's cost.
fn get_has_spell(w: &mut World, c: ActionCall<'_>) -> R {
    let creature = live_entity(w, arg_object(&c, 1));
    // Known and affordable: a pool below the cost answers 0.
    let spell = arg_int(&c, 0);
    let answer = creature.is_some_and(|e| w.knows_spell(e, spell) && w.can_afford(e, spell));
    w.ai.stats.has_spell_calls += 1;
    w.ai.stats.has_spell_yes += u64::from(answer);
    yes(answer)
}

// ---- using a talent --------------------------------------------------------------

/// Uses a talent on a target. A feat that is a mode against an
/// enemy (a category and no `targetself`) is an attack: the user attacks the
/// target as `ActionAttack` does, and the feat is recorded as its last
/// combat feat. The feat's own bonuses and penalties arrive with effects
/// and are counted. A Force power is cast at the target
/// (ADR-0028). A self mode and a skill are counted and refused. `item` is
/// the item an item talent from a search carries.
fn use_talent(
    w: &mut World,
    owner: Option<ScriptObject>,
    talent: Option<(TalentKind, i32)>,
    item: Option<cotoroid_protocol::ItemId>,
    special: bool,
    target: Option<EntityId>,
) {
    let Some((kind, id)) = talent else {
        count(&mut w.ai.stats.talent_uses, "invalid");
        return;
    };
    match kind {
        TalentKind::Feat => {
            let Some(aimed_at) = target else {
                count(&mut w.ai.stats.talent_uses, "feat:no_target");
                return;
            };
            // Every feat goes to a combat-round
            // request, whatever its category, self-target cell or hostile
            // flag. On the user or a friend (relationship above 89) that is
            // one feedback message and nothing else.
            if let Some(ScriptObject::Entity(user)) = owner
                && (user == aimed_at || w.reputation_of(user, aimed_at).is_some_and(|r| r > 89))
            {
                count(&mut w.ai.stats.talent_uses, "feat:on_friend");
                return;
            }
            let queued = w.combat.stats.queued;
            // (66a, ADR-0022 amendment 12) A feat of one of the six attack
            // modes is that mode, at its rank, for the attack's first round;
            // any other attack feat is still an ordinary attack (counted).
            // (ADR-0056 decision 15) The creature the player controls fights
            // in the mode the player chose: its content's feat is a plain
            // attack, and no feat is recorded.
            let leader = matches!(owner, Some(ScriptObject::Entity(e))
                if crate::ai::tactics::takes_orders_only(w, e));
            let mode = if leader { None } else { w.mode_of_feat(id) };
            let used = match w.queue_script_mode_attack(owner, target, false, mode) {
                crate::combat::ScriptAttack::Attack(used) => used,
                crate::combat::ScriptAttack::Talent => {
                    // (ADR-0056 phase 2) The party tactician used a hostile
                    // talent instead; no feat is recorded.
                    count(&mut w.ai.stats.talent_uses, "feat:talent_instead");
                    return;
                }
            };
            if w.combat.stats.queued == queued {
                // The attack itself was refused (a dead or uncommandable user).
                count(&mut w.ai.stats.talent_uses, "feat:attack_refused");
                return;
            }
            if leader {
                count(&mut w.ai.stats.talent_uses, "feat:leader_plain_attack");
                return;
            }
            if mode.is_some() {
                count(&mut w.ai.stats.talent_uses, "feat:mode_attack");
            } else {
                count(&mut w.ai.stats.talent_uses, "feat:attack");
                *w.ai.stats.feat_modes_unmodelled.entry(id).or_insert(0) += 1;
            }
            if let Some(ScriptObject::Entity(e)) = owner {
                // (ADR-0056) The feat recorded is the one the attack uses: the
                // script's, unless the party tactician chose another mode (a
                // plain attack it chose records none).
                if used == mode {
                    w.ai.last_feat.insert(e, id);
                } else if let Some(m) = used {
                    w.ai.last_feat.insert(e, m.feat);
                }
            }
        }
        // A Force power is cast (ADR-0028; ADR-0022 amendment 1 decision 16
        // refused it until then).
        TalentKind::Spell => {
            // (ADR-0056 phase 3, decision 11.8) A heal, buff or hostile power a
            // Smart search answered in this tick goes to the creature it was
            // chosen for.
            let target = match owner {
                Some(ScriptObject::Entity(e)) => w.take_smart_pick(e, id).or(target),
                _ => target,
            };
            let Some(target) = target else {
                count(&mut w.ai.stats.talent_uses, "spell:no_target");
                return;
            };
            // (ADR-0056 decision 11.8) No blast that may catch a friend, at the
            // creature the script really aims at.
            if let Some(ScriptObject::Entity(e)) = owner
                && crate::ai::tactics::friendly_fire_refused(
                    w,
                    e,
                    crate::ai::tactics::TalentUse {
                        spell: id,
                        item,
                        special,
                    },
                    crate::ai::tactics::BlastAim::Object(target),
                )
            {
                count(&mut w.ai.stats.talent_uses, "spell:friendly_fire");
                return;
            }
            cast_talent(
                w,
                owner,
                id,
                item,
                special,
                crate::powers::CastTarget::Object(target),
                "spell:cast",
            );
        }
        TalentKind::Skill => count(&mut w.ai.stats.talent_uses, "skill:refused"),
    }
}

/// A power talent: the cast is queued (counted as `key`), or refused
/// (counted by spell row). (Amendment 21) The user's
/// items are searched first, with no ownership test: the item the talent
/// carries while the user still holds it, else a worn item that casts the
/// power, else the most recently added carried one. Then the use is that
/// item's: the cast carries the item, costs no Force points, and spends
/// the item's charge or unit when it takes effect (ADR-0030), as `UseItem`
/// does. Without an item the power is cast as usual, paid for and checked
/// against the Force points, but need not be known (the fallback cast
/// of an unknown power proceeds); a special ability is cast at no
/// cost.
pub(crate) fn cast_talent(
    w: &mut World,
    owner: Option<ScriptObject>,
    id: i32,
    carried: Option<cotoroid_protocol::ItemId>,
    selected_special: bool,
    target: crate::powers::CastTarget,
    key: &str,
) -> bool {
    // (ADR-0056 decision 15) The creature the player
    // controls uses no power, stim, shield, pack or grenade its content's AI
    // chose: only the player's orders.
    if let Some(ScriptObject::Entity(e)) = owner
        && crate::ai::tactics::takes_orders_only(w, e)
    {
        w.ai.stats.tactics_leader_talents_withheld += 1;
        count(&mut w.ai.stats.talent_uses, "spell:leader_orders_only");
        return false;
    }
    // (ADR-0056 decision 16) A companion waiting for the party casts no
    // hostile power at a creature the party is not fighting.
    if let Some(ScriptObject::Entity(e)) = owner
        && let crate::powers::CastTarget::Object(t) = target
        && w.power(id).is_some_and(|p| p.hostile)
        && crate::ai::support::engagement_refuses(w, e, t)
    {
        w.ai.stats.engage_refused += 1;
        count(&mut w.ai.stats.talent_uses, "spell:engagement");
        return false;
    }
    let (item, special) = match owner {
        Some(ScriptObject::Entity(e)) => {
            let item = carried
                .filter(|it| {
                    w.holds_talent_item(e, *it) && w.item_activation_spells(*it).contains(&id)
                })
                .or_else(|| w.item_for_talent(e, id));
            // (ADR-0056 decision 12) A Smart companion that knows the power
            // itself (or has it as a special ability) casts it so; the party's
            // grenade of the same row stays the player's.
            let item = item.filter(|_| {
                !(crate::ai::tactics::kept_for_player(w, e, id, item)
                    && (w.knows_spell(e, id) || w.special_abilities(e).contains(&id)))
            });
            // A talent the selector took from the special list is a
            // special cast even when a class list has the power too; a row
            // talent is special only when the creature does not know it.
            let special = item.is_none()
                && w.special_abilities(e).contains(&id)
                && (selected_special || !w.knows_spell(e, id));
            (item, special)
        }
        _ => (None, false),
    };
    // (ADR-0056 decision 12) A Smart companion never throws a grenade: a
    // hostile power from a carried item is the player's alone, whatever
    // path the script took to it (a search, its own talent, a place).
    if let Some(ScriptObject::Entity(e)) = owner
        && crate::ai::tactics::kept_for_player(w, e, id, item)
    {
        w.ai.stats.tactics_grenades_withheld += 1;
        count(&mut w.ai.stats.talent_uses, "spell:kept_for_player");
        return false;
    }
    let cheat = crate::powers::CastFlags {
        cheat: true,
        ..crate::powers::CastFlags::default()
    };
    let (flags, via) = if item.is_some() {
        (cheat, "talent_item")
    } else if special {
        (cheat, "talent_special")
    } else {
        let fallback = crate::powers::CastFlags {
            unlearned: true,
            ..crate::powers::CastFlags::default()
        };
        (fallback, "talent")
    };
    let queued = w.queue_cast_with_item(owner, id, Some(target), flags, via, item);
    let key = if item.is_some() && queued {
        if key == "spell:cast" {
            "item:use"
        } else {
            "item:use_at_location"
        }
    } else {
        key
    };
    if queued {
        count(&mut w.ai.stats.talent_uses, key);
    } else {
        count(&mut w.ai.stats.talent_uses, "spell:refused");
        *w.ai.stats.spells_refused.entry(id).or_insert(0) += 1;
    }
    queued
}

/// `ActionUseTalentOnObject(tChosenTalent, oTarget)`.
fn action_use_talent_on_object(w: &mut World, c: ActionCall<'_>) -> R {
    let talent = talent_arg(w, &c, 0);
    let target = live_entity(w, arg_object(&c, 1));
    let owner = caller(w, &c);
    let item = talent_item(w, &c, 0);
    let special = talent_special(w, &c, 0);
    use_talent(w, owner, talent, item, special, target);
    Ok(HostValue::Void)
}

/// `ActionUseFeat(nFeat, oTarget)`: the feat as a talent.
fn action_use_feat(w: &mut World, c: ActionCall<'_>) -> R {
    let target = live_entity(w, arg_object(&c, 1));
    let owner = caller(w, &c);
    use_talent(
        w,
        owner,
        Some((TalentKind::Feat, arg_int(&c, 0))),
        None,
        false,
        target,
    );
    Ok(HostValue::Void)
}

/// `ActionUseTalentAtLocation(tChosenTalent, lTargetLocation)`: a Force
/// power is cast at the place (ADR-0028); no feat is aimed at a place, and
/// skills are refused (counted).
fn action_use_talent_at_location(w: &mut World, c: ActionCall<'_>) -> R {
    let talent = talent_arg(w, &c, 0);
    if let Some((TalentKind::Spell, id)) = talent {
        let location = match c.args.get(1) {
            Some(HostValue::Engine(EngineType::Location, h)) => w
                .script
                .as_deref()
                .and_then(|s| s.locations.get(h.0).copied()),
            _ => None,
        };
        let Some(location) = location else {
            count(&mut w.ai.stats.talent_uses, "spell:no_target");
            return Ok(HostValue::Void);
        };
        let owner = caller(w, &c);
        let item = talent_item(w, &c, 0);
        let special = talent_special(w, &c, 0);
        // (ADR-0056 decision 11.8) No blast that may catch a friend there.
        if let Some(ScriptObject::Entity(e)) = owner
            && crate::ai::tactics::friendly_fire_refused(
                w,
                e,
                crate::ai::tactics::TalentUse {
                    spell: id,
                    item,
                    special,
                },
                crate::ai::tactics::BlastAim::Point(cotoroid_protocol::Position::new(
                    location.x_mm,
                    location.y_mm,
                    location.z_mm,
                )),
            )
        {
            count(&mut w.ai.stats.talent_uses, "spell:friendly_fire");
            return Ok(HostValue::Void);
        }
        cast_talent(
            w,
            owner,
            id,
            item,
            special,
            crate::powers::CastTarget::Location(location),
            "spell:cast_at_location",
        );
        return Ok(HostValue::Void);
    }
    let key = talent.map_or("invalid", |(k, _)| match k {
        TalentKind::Spell => "spell:refused_at_location",
        TalentKind::Feat => "feat:refused_at_location",
        TalentKind::Skill => "skill:refused_at_location",
    });
    count(&mut w.ai.stats.talent_uses, key);
    Ok(HostValue::Void)
}

/// `GetAttemptedSpellTarget()`: the object of the cast at the front of
/// `OBJECT_SELF`'s queue (ADR-0028), else `OBJECT_INVALID`.
fn get_attempted_spell_target(w: &mut World, c: ActionCall<'_>) -> R {
    let target = caller_entity(w, &c)
        .and_then(|e| w.front_cast(e))
        .and_then(|(_, a)| a.target.object())
        .filter(|t| w.contains(*t));
    Ok(HostValue::Object(target.map_or(ObjectId::INVALID, |t| {
        objects::encode(ScriptObject::Entity(t))
    })))
}

// ---- styles and state ------------------------------------------------------------

/// `GetNPCAIStyle(oCreature)`: `NPC_AISTYLE_DEFAULT_ATTACK` (0) until set.
fn get_npc_ai_style(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.style_calls += 1;
    let style = live_entity(w, arg_object(&c, 0)).map_or(0, |e| w.npc_ai_style(e));
    Ok(HostValue::Int(style))
}

/// `SetNPCAIStyle(oCreature, nStyle)`.
fn set_npc_ai_style(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.style_calls += 1;
    if let Some(e) = live_entity(w, arg_object(&c, 0)) {
        w.ai.npc_style.insert(e, arg_int(&c, 1));
    }
    Ok(HostValue::Void)
}

/// `GetPartyAIStyle()`: `PARTY_AISTYLE_AGGRESSIVE` (0) until set.
fn get_party_ai_style(w: &mut World, _c: ActionCall<'_>) -> R {
    w.ai.stats.style_calls += 1;
    Ok(HostValue::Int(w.ai.party_style))
}

/// `SetPartyAIStyle(nStyle)`.
fn set_party_ai_style(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.style_calls += 1;
    w.ai.party_style = arg_int(&c, 0);
    Ok(HostValue::Void)
}

/// `GetUserActionsPending()`: whether `OBJECT_SELF` has an action the player
/// ordered on its queue, or is the party leader (the creature the player
/// commands) with any action on its queue (ADR-0022 amendment 31). A
/// follower ordered to cast and then left for another member keeps its order:
/// the generic AI does not clear it.
fn get_user_actions_pending(w: &mut World, c: ActionCall<'_>) -> R {
    let pending = caller_entity(w, &c).is_some_and(|e| {
        let leader = w.control.leader() == Some(e);
        w.script
            .as_deref()
            .and_then(|s| s.objects.get(&e))
            .is_some_and(|o| o.actions.iter().any(|q| q.user || leader))
    });
    w.ai.stats.user_actions_calls += 1;
    w.ai.stats.user_actions_yes += u64::from(pending);
    yes(pending)
}

/// `GetIsDebilitated(oCreature)`: whether an effect holds the creature
/// (stun, paralysis and the other holding states of ADR-0026).
fn get_is_debilitated(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.debilitated_calls += 1;
    let held = live_entity(w, arg_object(&c, 0)).is_some_and(|id| w.is_debilitated(id));
    yes(held)
}

/// The `ACTION_*` value of a queued action.
fn action_code(w: &World, owner: EntityId, action: &Action) -> i32 {
    let k = |name: &str, fallback: i32| w.script_constant(name, fallback);
    match action {
        Action::Attack(_) => k("ACTION_ATTACKOBJECT", 3),
        Action::Cast(c) if c.item.is_some() => k("ACTION_ITEMCASTSPELL", 19),
        Action::Cast(_) => k("ACTION_CASTSPELL", 4),
        Action::MoveTo { .. }
        | Action::MoveAway { .. }
        | Action::JumpTo { .. }
        | Action::RandomWalk(_) => k("ACTION_MOVETOPOINT", 0),
        Action::FollowOwner(_) => k("ACTION_FOLLOWOWNER", 43),
        Action::FollowObject(_) => k("ACTION_FOLLOW", 35),
        Action::Skill(_) => k("ACTION_USESKILL", 12),
        Action::Wait { .. }
        | Action::Animate { .. }
        | Action::PauseConversation(_)
        | Action::Quick(_) => k("ACTION_WAIT", 36),
        Action::StartConversation { .. } => k("ACTION_DIALOGOBJECT", 7),
        Action::Interact(i) => match i.act {
            crate::interact::Act::OpenDoor => k("ACTION_OPENDOOR", 5),
            crate::interact::Act::CloseDoor => k("ACTION_CLOSEDOOR", 6),
            crate::interact::Act::UsePlaceable => k("ACTION_USEOBJECT", 15),
            crate::interact::Act::Security => k("ACTION_OPENLOCK", 13),
            crate::interact::Act::Default => {
                let kind = w.entities.get(&i.target).map(|e| e.kind);
                match kind {
                    Some(EntityKind::Door) => k("ACTION_OPENDOOR", 5),
                    Some(EntityKind::Creature) if i.target != owner => k("ACTION_DIALOGOBJECT", 7),
                    _ => k("ACTION_USEOBJECT", 15),
                }
            }
        },
        Action::Item(_) | Action::DoCommand(_) => k("ACTION_INVALID", 65535),
    }
}

/// `GetCurrentAction(oObject)`: the `ACTION_*` value of the action at the
/// front of the object's queue; `ACTION_QUEUEEMPTY` when it has none;
/// `ACTION_INVALID` for an invalid object, and for the kinds of action that
/// have no value of their own (an item action, a queued command).
fn get_current_action(w: &mut World, c: ActionCall<'_>) -> R {
    let value = match objects::decode(arg_object(&c, 0)).filter(|o| w.object_exists(*o)) {
        None => w.script_constant("ACTION_INVALID", 65535),
        Some(object) => {
            let front = w
                .script
                .as_deref()
                .and_then(|s| s.obj(object))
                .and_then(|o| o.actions.front())
                .map(|q| q.action.clone());
            match (front, object) {
                (Some(action), ScriptObject::Entity(e)) => action_code(w, e, &action),
                _ => w.script_constant("ACTION_QUEUEEMPTY", 65534),
            }
        }
    };
    *w.ai.stats.current_action.entry(value).or_insert(0) += 1;
    Ok(HostValue::Int(value))
}

/// `CancelCombat(oidCreature)`: the creature's action queue is cleared (an
/// attack ends `Cancelled(ClearAllActions)`) and it is no longer in combat.
/// The combat state ends whatever the creature's commandable flag,
/// so `GetIsInCombat` is false in the same script; the queue clear is the one
/// `ClearAllActions` is, which an uncommandable creature refuses.
fn cancel_combat(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.cancel_combat_calls += 1;
    if let Some(e) = live_entity(w, arg_object(&c, 0)) {
        let commandable = w
            .script
            .as_deref()
            .and_then(|s| s.obj(ScriptObject::Entity(e)))
            .is_none_or(|o| o.commandable);
        if commandable {
            w.clear_actions(ScriptObject::Entity(e));
        } else if let Some(s) = w.script.as_deref_mut() {
            s.stats.refused_uncommandable += 1;
        }
        let c = w.combatant_mut(e);
        c.combat_until = None;
        c.fake_until = None;
        // (ADR-0022 amendment 33) Its round timer is reset too.
        w.combat.next_round_at.remove(&e);
    }
    Ok(HostValue::Void)
}

/// `GetName(oObject)`: a creature's first name and last name from the talk
/// table (else the embedded text), joined by a space; a placeable's
/// `LocName` the same way (ADR-0024 amendment 14); empty for anything else,
/// and when no talk table is attached. A creature whose sheet
/// carries a name (the player with a spec name, ADR-0044) answers that name.
fn get_name(w: &mut World, c: ActionCall<'_>) -> R {
    let entity = live_entity(w, arg_object(&c, 0));
    let sheet_name = entity
        .and_then(|e| w.sheet(e))
        .and_then(|s| s.name.as_ref())
        .map(crate::creature::PlayerName::full);
    let text = sheet_name
        .or_else(|| {
            entity.and_then(|e| w.ai.names.get(&e)).map(|n| {
                let part = |p: &crate::ai::NamePart| {
                    p.strref
                        .and_then(|s| w.talk.as_ref().and_then(|t| t.text(s)))
                        .or_else(|| p.own_text(w.talk.as_deref()))
                        .unwrap_or_default()
                };
                let (first, last) = (part(&n.first), part(&n.last));
                match (first.is_empty(), last.is_empty()) {
                    (_, true) => first,
                    (true, false) => last,
                    (false, false) => format!("{first} {last}"),
                }
            })
        })
        // A placeable answers with its `LocName` (ADR-0024 amendment 14):
        // content reads numbers from placeables' names.
        .or_else(|| entity.and_then(|e| w.placeable_name(e)))
        .unwrap_or_default();
    w.ai.stats.name_calls += 1;
    w.ai.stats.name_found += u64::from(!text.is_empty());
    Ok(HostValue::String(ScriptString::new(text.as_bytes())))
}

// ---- shouts -----------------------------------------------------------------------

/// `SetListening(oObject, bValue)`.
fn set_listening(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.listen_calls += 1;
    if let Some(e) = live_entity(w, arg_object(&c, 0)) {
        w.ai.listeners.entry(e).or_default().listening = arg_int(&c, 1) != 0;
    }
    Ok(HostValue::Void)
}

/// `GetIsListening(oObject)`.
fn get_is_listening(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.listen_calls += 1;
    let on = live_entity(w, arg_object(&c, 0))
        .and_then(|e| w.ai.listeners.get(&e))
        .is_some_and(|l| l.listening);
    yes(on)
}

/// `SetListenPattern(oObject, sPattern, nNumber)`: a pattern set again
/// takes the new number; it does not make the object listen.
fn set_listen_pattern(w: &mut World, c: ActionCall<'_>) -> R {
    w.ai.stats.listen_calls += 1;
    let pattern = arg_string(&c, 1);
    let number = arg_int(&c, 2);
    if let Some(e) = live_entity(w, arg_object(&c, 0)) {
        let patterns = &mut w.ai.listeners.entry(e).or_default().patterns;
        match patterns.iter_mut().find(|(p, _)| *p == pattern) {
            Some(slot) => slot.1 = number,
            None => patterns.push((pattern, number)),
        }
    }
    Ok(HostValue::Void)
}

/// `TestStringAgainstPattern(sPattern, sStringToTest)`.
fn test_string_against_pattern(_w: &mut World, c: ActionCall<'_>) -> R {
    yes(pattern_matches(&arg_string(&c, 0), &arg_string(&c, 1)))
}

/// The kinds of speech volume (`TALKVOLUME_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Volume {
    Talk,
    Shout,
    Whisper,
    SilentTalk,
    SilentShout,
}

impl Volume {
    /// The reach (mm) of the volume (ADR-0022 amendment 46).
    pub(crate) fn reach_mm(self) -> i64 {
        match self {
            Self::Talk => SPEECH_TALK_RANGE_MM,
            Self::Shout => SPEECH_SHOUT_RANGE_MM,
            Self::Whisper => SPEECH_WHISPER_RANGE_MM,
            Self::SilentTalk => SPEECH_SILENT_TALK_RANGE_MM,
            Self::SilentShout => SPEECH_SILENT_SHOUT_RANGE_MM,
        }
    }

    /// Whether a player at `distance_mm` is shown the text:
    /// talk and whisper within their reach, shout always, the
    /// silent volumes never.
    pub(crate) fn shown_to_player(self, distance_mm: i64) -> bool {
        match self {
            Self::Talk | Self::Whisper => distance_mm <= self.reach_mm(),
            Self::Shout => true,
            Self::SilentTalk | Self::SilentShout => false,
        }
    }
}

/// `SpeakString(sStringToSpeak, nTalkVolume)`:
/// a listener is notified only if it is not the speaker, is
/// listening and alive, is within the reach of the volume, and its first
/// matching pattern has a number; creature to creature it must also have
/// heard the speaker through perception (`GetObjectHeard`), and for
/// `TALKVOLUME_SILENT_TALK` also have seen the speaker or stand within 10 m.
/// The notified listener gets its conversation hook one tick later with
/// `GetLastSpeaker` the speaker and `GetListenPatternNumber` that number.
/// Reach: talk 1000 m, shout 250 m (ADR-0022 amendment 46), whisper 3 m,
/// silent talk 35 m, silent shout 1000 m; an unrecognised volume is talk.
/// The core has no display event for speech text (`Volume::shown_to_player`
/// holds the rule for when there is one). A listener in the conversation in
/// progress is counted and still served. All entities share the
/// speaker's area.
fn speak_string(w: &mut World, c: ActionCall<'_>) -> R {
    let text = arg_string(&c, 0);
    let volume = arg_int(&c, 1);
    let Some(speaker) = caller_entity(w, &c) else {
        return Ok(HostValue::Void);
    };
    count(&mut w.ai.stats.spoken, &text);
    *w.ai.stats.spoken_by_volume.entry(volume).or_insert(0) += 1;
    let kind = if volume == w.script_constant("TALKVOLUME_WHISPER", 1) {
        Volume::Whisper
    } else if volume == w.script_constant("TALKVOLUME_SHOUT", 2) {
        Volume::Shout
    } else if volume == w.script_constant("TALKVOLUME_SILENT_TALK", 3) {
        Volume::SilentTalk
    } else if volume == w.script_constant("TALKVOLUME_SILENT_SHOUT", 4) {
        Volume::SilentShout
    } else {
        Volume::Talk
    };
    let reach = i128::from(kind.reach_mm());
    let is_creature = |w: &World, id: EntityId| {
        w.entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player))
    };
    let speaker_is_creature = is_creature(w, speaker);
    let at = w.entities.get(&speaker).map(|e| e.position);
    let now = w.tick().0;
    // The player is shown the text.
    let shown = w.player().is_some_and(|p| {
        let dist = match (at, w.entities.get(&p)) {
            (Some(a), Some(e)) => {
                let (dx, dy, dz) = (
                    i128::from(e.position.x_mm - a.x_mm),
                    i128::from(e.position.y_mm - a.y_mm),
                    i128::from(e.position.z_mm - a.z_mm),
                );
                i64::try_from((dx * dx + dy * dy + dz * dz).isqrt()).unwrap_or(i64::MAX)
            }
            _ => i64::MAX,
        };
        p != speaker && kind.shown_to_player(dist)
    });
    w.ai.stats.shown_to_player += u64::from(shown);
    let mut deliveries: Vec<(EntityId, i32)> = Vec::new();
    for (id, listener) in &w.ai.listeners {
        if *id == speaker || !listener.listening || w.is_dead(*id) {
            continue;
        }
        let Some(number) = listener
            .patterns
            .iter()
            .find(|(p, _)| pattern_matches(p, &text))
            .map(|(_, n)| *n)
        else {
            continue;
        };
        let (Some(a), Some(e)) = (at, w.entities.get(id)) else {
            continue;
        };
        let dx = i128::from(e.position.x_mm - a.x_mm);
        let dy = i128::from(e.position.y_mm - a.y_mm);
        let dz = i128::from(e.position.z_mm - a.z_mm);
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if dist_sq > reach * reach {
            continue;
        }
        if speaker_is_creature && is_creature(w, *id) {
            // Heard through perception; "heard" is the listener's hearing
            // set (`object_heard`), "seen" its sight set (`object_seen`).
            if !w.object_heard(*id, speaker) {
                continue;
            }
            let near = i128::from(SPEECH_SILENT_TALK_NEAR_MM);
            if kind == Volume::SilentTalk
                && !(w.object_seen(*id, speaker) || dist_sq <= near * near)
            {
                continue;
            }
        }
        deliveries.push((*id, number));
    }
    let mut heard = 0u64;
    for (listener, number) in deliveries {
        let in_conversation = w.in_conversation(ScriptObject::Entity(listener));
        let Some(state) = w.script.as_deref_mut() else {
            break;
        };
        if !state
            .objects
            .get(&listener)
            .is_some_and(|o| o.hooks.contains_key(&ScriptHook::Dialogue))
        {
            continue;
        }
        state.push(
            now + 1,
            Job::Hook {
                owner: ScriptObject::Entity(listener),
                hook: ScriptHook::Dialogue,
                data: EventData {
                    speaker: Some(ScriptObject::Entity(speaker)),
                    listen_pattern: Some(number),
                    ..EventData::default()
                },
            },
        );
        *w.ai.stats.heard.entry(number).or_insert(0) += 1;
        if in_conversation {
            w.ai.stats.heard_in_conversation += 1;
        }
        heard += 1;
    }
    if heard == 0 {
        w.ai.stats.unheard += 1;
    }
    Ok(HostValue::Void)
}

#[cfg(test)]
mod tests {
    use super::Volume;

    #[test]
    fn a_talk_reaches_further_than_a_shout() {
        assert_eq!(Volume::Talk.reach_mm(), 1_000_000);
        assert_eq!(Volume::Shout.reach_mm(), 250_000);
        assert_eq!(Volume::Whisper.reach_mm(), 3_000);
        assert_eq!(Volume::SilentTalk.reach_mm(), 35_000);
        assert_eq!(Volume::SilentShout.reach_mm(), 1_000_000);
    }

    #[test]
    fn the_player_is_shown_text_by_volume() {
        assert!(Volume::Talk.shown_to_player(1_000_000));
        assert!(!Volume::Talk.shown_to_player(1_000_001));
        assert!(Volume::Whisper.shown_to_player(3_000));
        assert!(!Volume::Whisper.shown_to_player(3_001));
        assert!(Volume::Shout.shown_to_player(i64::MAX));
        assert!(!Volume::SilentTalk.shown_to_player(0));
        assert!(!Volume::SilentShout.shown_to_player(0));
    }
}
