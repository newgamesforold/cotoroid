// SPDX-License-Identifier: GPL-3.0-or-later

//! Active effects: what a creature is under now (shields and how much they
//! have left, Force buffs, harms), grouped the way a player thinks of them,
//! for the effects row of the combat HUD and the character sheet.
//!
//! Presentation only, like the status looks (`status_looks.rs`): a function
//! of the world's effect list, read on demand. Nothing here reaches the
//! core, the protocol, the snapshot or a save, and a world restored from a
//! save shows the same row at once. Generic: a group's name, picture and
//! text follow the effect's kind, the power's `spells.2da` row and the
//! `effecticon.2da` table, never a module, tag or resref.
//!
//! One group is one thing the player did or suffered: every effect of one
//! power (`spell_id`), else every effect of one link, else one effect alone.
//! Visual-only effects, beams, pushes and instant effects are left out: they
//! have no lasting gameplay meaning to show.

use std::collections::BTreeMap;

use cotoroid_core::EffectKind;
use cotoroid_core::effects::{Effect, StateKind};
use cotoroid_protocol::{EffectDuration, EntityId};

use super::Stepper;
use super::status_looks::StatusLook;

/// The glyph categories a group can show when it has no picture, in the order
/// that decides which one a group with several effects shows: the first one
/// any of its effects has.
const GLYPH_ORDER: [&str; 18] = [
    "shield",
    "stasis",
    "stun",
    "sleep",
    "force_held",
    "fear",
    "confused",
    "poison",
    "rooted",
    "slow",
    "static",
    "weakened",
    "haste",
    "strengthened",
    "immune",
    "heal",
    "concealed",
    "other",
];

/// The picture of a condition with no power or script icon of its own, by
/// glyph: the labels of the rows whose icon stands for it, tried in order in
/// `effecticon.2da` and then `spells.2da` (matched by what a row says it is,
/// never by its number). The original draws nothing for such an effect (an
/// item's poison, a script's bare stun); these are this build's choice
/// (ADR-0026 amendment 35, provisional). `"other"` takes the strengthened or
/// weakened picture by whether the group helps.
const GLYPH_LABELS: [(&str, &[&str]); 17] = [
    (
        "shield",
        &["ITEM_ABILITY_ENERGY_SHIELD", "FORCE_POWER_FORCE_SHIELD"],
    ),
    ("stasis", &["FORCE_POWER_STASIS"]),
    ("stun", &["FORCE_POWER_STUN"]),
    ("sleep", &["FORCE_POWER_MASS_STASIS"]),
    ("force_held", &["FORCE_POWER_CHOKE"]),
    ("fear", &["FORCE_POWER_FEAR"]),
    ("confused", &["FORCE_POWER_INSANITY"]),
    ("poison", &["FORCE_POWER_PLAGUE"]),
    ("rooted", &["ITEM_ABILITY_GRENADE_ADHESIVE"]),
    ("slow", &["FORCE_POWER_SLOW"]),
    ("haste", &["FORCE_POWER_SPEED_BURST"]),
    ("static", &["FORCE_POWER_SUPRESS_FORCE"]),
    ("weakened", &["FORCE_POWER_AFFLICTION"]),
    ("strengthened", &["FORCE_POWER_FORCE_VALOR"]),
    ("immune", &["FORCE_POWER_FORCE_IMMUNITY"]),
    ("heal", &["FORCE_POWER_HEAL", "FORCE_POWER_CURE"]),
    ("concealed", &["SPECIAL_ABILITY_CAMOFLAGE"]),
];

/// The labels whose picture stands for `glyph` (see [`GLYPH_LABELS`]).
fn glyph_labels(glyph: &str, good: bool) -> &'static [&'static str] {
    let glyph = match glyph {
        "other" if good => "strengthened",
        "other" => "weakened",
        g => g,
    };
    GLYPH_LABELS
        .iter()
        .find(|(g, _)| *g == glyph)
        .map_or(&[], |(_, labels)| labels)
}

/// The `effecticon.2da` labels an item power's own label may have there:
/// itself, and itself without a trailing grade (`DROID_ITEM_STUN_RAY_1` is
/// the table's `DROID_ITEM_STUN_RAY`).
fn item_icon_labels(spell_label: &str) -> Vec<String> {
    let label = spell_label.trim().to_ascii_uppercase();
    let mut out = vec![label.clone()];
    if let Some((stem, grade)) = label.rsplit_once('_')
        && !grade.is_empty()
        && grade.bytes().all(|b| b.is_ascii_digit())
    {
        out.push(stem.to_owned());
    }
    out
}

/// The abilities in the order of the script language's `ABILITY_*` numbers.
const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];

/// One group of effects on one creature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectGroup {
    /// The group's stable id: `s:<spell id>`, `l:<link>` or `e:<effect id>`.
    pub key: String,
    /// The power's number, -1 for none.
    pub spell_id: i32,
    /// What the group is called; never empty.
    pub name: String,
    /// The category of a fallback glyph (`GLYPH_ORDER`).
    pub glyph: &'static str,
    /// The picture's resref (lowercase), empty for none.
    pub icon: String,
    /// The `SetEffectIcon` row an effect of the group carries, if any.
    pub effect_icon: Option<i32>,
    /// Whether the group only helps.
    pub good: bool,
    /// Whether any effect of the group is permanent.
    pub permanent: bool,
    /// Ticks until the longest temporary effect ends (0 when permanent).
    pub ticks_left: u64,
    /// The whole length of that same effect, from its arrival to its end (0
    /// when permanent): with `ticks_left`, the share of its time gone.
    pub ticks_total: u64,
    /// What a shield of the group can still absorb, -1 for no shield.
    pub shield_left: i32,
    /// What the shield started with, -1 when not known.
    pub shield_max: i32,
    /// The `forceshields.2da` rows of the group's shields.
    pub shield_rows: Vec<i32>,
    /// One short line per effect, without repeats.
    pub lines: Vec<String>,
}

/// How one effect reads: its name, line, glyph and whether it helps.
struct Reading {
    name: String,
    line: String,
    glyph: &'static str,
    good: bool,
}

/// The percent change in words ("+25%").
fn percent(value: i32) -> String {
    format!("{value:+}%")
}

/// `amount` as a signed number, the sign of a decrease flipped.
fn signed(amount: i32, harm: bool) -> i32 {
    if harm { -amount.abs() } else { amount.abs() }
}

fn ability_name(ability: i32) -> String {
    usize::try_from(ability)
        .ok()
        .and_then(|i| ABILITIES.get(i))
        .map_or_else(|| "Ability".to_owned(), |n| (*n).to_owned())
}

fn reading(name: &str, line: String, glyph: &'static str, good: bool) -> Option<Reading> {
    Some(Reading {
        name: name.to_owned(),
        line,
        glyph,
        good,
    })
}

/// A parenthesised list of damage types, empty for none.
fn types_suffix(types: &[String]) -> String {
    if types.is_empty() {
        String::new()
    } else {
        format!(" ({})", types.join(", "))
    }
}

/// How an effect of `kind` reads, `None` for a kind that is not shown (a
/// visual, a beam, a push, a disguise or an instant effect). `types` names the
/// damage types of a `DAMAGE_TYPE_*` mask. Every kind is listed, so a new one
/// does not compile until it is named here.
#[allow(clippy::too_many_lines)]
fn read_kind(kind: &EffectKind, types: &dyn Fn(i32) -> Vec<String>) -> Option<Reading> {
    let glyph_of = |harm: bool| {
        StatusLook::of(kind).map_or(if harm { "weakened" } else { "other" }, |l| l.name())
    };
    match *kind {
        EffectKind::Heal { .. }
        | EffectKind::Resurrection
        | EffectKind::Damage { .. }
        | EffectKind::Death
        | EffectKind::HealForcePoints { .. }
        | EffectKind::DamageForcePoints { .. }
        | EffectKind::ForceFizzle
        | EffectKind::ForceResisted { .. }
        | EffectKind::LightsaberThrow { .. }
        | EffectKind::ForcePushTargeted { .. }
        | EffectKind::Disguise { .. }
        | EffectKind::Visual { .. }
        | EffectKind::Beam { .. }
        | EffectKind::State(StateKind::Pushed) => None,
        EffectKind::AbilityIncrease { ability, amount } => {
            let n = ability_name(ability);
            let name = format!("{n} {:+}", signed(amount, false));
            reading(&name, name.clone(), glyph_of(false), true)
        }
        EffectKind::AbilityDecrease { ability, amount } => {
            let n = ability_name(ability);
            let name = format!("{n} {:+}", signed(amount, true));
            reading(&name, name.clone(), glyph_of(true), false)
        }
        EffectKind::DefenceIncrease { amount, .. } => reading(
            "Defence up",
            format!("{:+} Defence", signed(amount, false)),
            glyph_of(false),
            true,
        ),
        EffectKind::DefenceDecrease { amount, .. } => reading(
            "Defence down",
            format!("{:+} Defence", signed(amount, true)),
            glyph_of(true),
            false,
        ),
        EffectKind::AttackIncrease { amount, .. } => reading(
            "Attack up",
            format!("{:+} Attack", signed(amount, false)),
            glyph_of(false),
            true,
        ),
        EffectKind::AttackDecrease { amount, .. } => reading(
            "Attack down",
            format!("{:+} Attack", signed(amount, true)),
            glyph_of(true),
            false,
        ),
        EffectKind::DamageIncrease { .. } => reading(
            "Damage up",
            "Extra damage".to_owned(),
            glyph_of(false),
            true,
        ),
        EffectKind::DamageDecrease { .. } => reading(
            "Damage down",
            "Reduced damage".to_owned(),
            glyph_of(true),
            false,
        ),
        EffectKind::SaveIncrease { amount, .. } => reading(
            "Saves up",
            format!("{:+} Saving throws", signed(amount, false)),
            glyph_of(false),
            true,
        ),
        EffectKind::SaveDecrease { amount, .. } => reading(
            "Saves down",
            format!("{:+} Saving throws", signed(amount, true)),
            glyph_of(true),
            false,
        ),
        EffectKind::SkillIncrease { amount, .. } => reading(
            "Skill up",
            format!("{:+} Skill", signed(amount, false)),
            glyph_of(false),
            true,
        ),
        EffectKind::SkillDecrease { amount, .. } => reading(
            "Skill down",
            format!("{:+} Skill", signed(amount, true)),
            glyph_of(true),
            false,
        ),
        EffectKind::SpeedIncrease { percent: p } => reading(
            "Faster",
            format!("{} Speed", percent(p.abs())),
            glyph_of(false),
            true,
        ),
        EffectKind::SpeedDecrease { percent: p } => reading(
            "Slowed",
            format!("{} Speed", percent(-p.abs())),
            glyph_of(true),
            false,
        ),
        EffectKind::TemporaryHitPoints { remaining, .. } => reading(
            "Temporary vitality",
            format!("{remaining} temporary hit points left"),
            "heal",
            true,
        ),
        EffectKind::TemporaryForcePoints { remaining, .. } => reading(
            "Temporary Force",
            format!("{remaining} temporary Force points left"),
            "heal",
            true,
        ),
        EffectKind::State(state) => {
            let (name, line, good) = match state {
                StateKind::Paralyze | StateKind::CutSceneParalyze => {
                    ("Held in stasis", "Cannot act or move", false)
                }
                StateKind::Stunned | StateKind::DroidStun | StateKind::CutSceneStunned => {
                    ("Stunned", "Stunned", false)
                }
                StateKind::Sleep => ("Asleep", "Asleep", false),
                StateKind::Horrified | StateKind::CutSceneHorrified => {
                    ("Terrified", "Cannot act", false)
                }
                StateKind::Choked => ("Choked", "Held by the Force", false),
                StateKind::Whirlwind => ("Lifted", "Held by the Force", false),
                StateKind::Pushed => return None,
            };
            reading(name, line.to_owned(), glyph_of(true), good)
        }
        EffectKind::Poison { .. } => reading("Poisoned", "Poisoned".to_owned(), "poison", false),
        EffectKind::Immunity { .. } => reading(
            "Immunity",
            "Immune to some effects".to_owned(),
            "immune",
            true,
        ),
        EffectKind::DamageResistance {
            damage_type,
            amount,
            limit,
            absorbed,
        } => {
            let suffix = types_suffix(&types(damage_type));
            let line = if limit > 0 {
                format!(
                    "Resists {amount} per hit{suffix}, {} more in all",
                    (limit - absorbed).max(0)
                )
            } else {
                format!("Resists {amount} per hit{suffix}")
            };
            reading("Resistance", line, "immune", true)
        }
        EffectKind::DamageReduction {
            amount,
            limit,
            absorbed,
            ..
        } => {
            let line = if limit > 0 {
                format!(
                    "Reduces each hit by {amount}, {} more in all",
                    (limit - absorbed).max(0)
                )
            } else {
                format!("Reduces each hit by {amount}")
            };
            reading("Damage reduction", line, "immune", true)
        }
        EffectKind::DamageImmunityIncrease {
            damage_type,
            percent: p,
        } => reading(
            "Damage resistance",
            format!("{p}% less damage{}", types_suffix(&types(damage_type))),
            glyph_of(false),
            true,
        ),
        EffectKind::DamageImmunityDecrease {
            damage_type,
            percent: p,
        } => reading(
            "Damage vulnerability",
            format!("{p}% more damage{}", types_suffix(&types(damage_type))),
            glyph_of(true),
            false,
        ),
        EffectKind::Regenerate { amount, .. } => reading(
            "Regeneration",
            format!("Regenerates {amount} hit points"),
            "heal",
            true,
        ),
        EffectKind::RegenerateForcePoints { amount, .. } => reading(
            "Force regeneration",
            format!("Regenerates {amount} Force points"),
            "heal",
            true,
        ),
        EffectKind::Haste => reading("Hasted", "Hasted".to_owned(), "haste", true),
        EffectKind::Slow => reading("Slowed", "Slowed".to_owned(), "slow", false),
        EffectKind::Concealment { percent: p } => reading(
            "Concealed",
            format!("{p}% of attacks on it miss"),
            "concealed",
            true,
        ),
        EffectKind::MissChance { percent: p } => reading(
            "Hampered",
            format!("{p}% of its attacks miss"),
            "weakened",
            false,
        ),
        EffectKind::AssuredHit => reading("Sure strike", "Attacks hit".to_owned(), "other", true),
        EffectKind::AssuredDeflection { .. } => reading(
            "Sure deflection",
            "Deflects ranged attacks".to_owned(),
            "other",
            true,
        ),
        EffectKind::Invisibility { .. } => {
            reading("Invisible", "Invisible".to_owned(), "concealed", true)
        }
        EffectKind::TrueSeeing => reading(
            "True sight",
            "Sees what is hidden".to_owned(),
            "other",
            true,
        ),
        EffectKind::SeeInvisible => reading(
            "Sees the unseen",
            "Sees invisible".to_owned(),
            "other",
            true,
        ),
        EffectKind::Entangle => reading(
            "Entangled",
            "Rooted to the spot".to_owned(),
            "rooted",
            false,
        ),
        EffectKind::Frightened => reading("Frightened", "Frightened".to_owned(), "fear", false),
        EffectKind::ForceResistanceIncrease { value } => reading(
            "Force resistance up",
            format!("{value:+} Force resistance"),
            glyph_of(false),
            true,
        ),
        EffectKind::ForceResistanceDecrease { value } => reading(
            "Force resistance down",
            format!("{:+} Force resistance", -value.abs()),
            glyph_of(true),
            false,
        ),
        EffectKind::SpellImmunity { .. } => reading(
            "Power immunity",
            "Immune to a Force power".to_owned(),
            "immune",
            true,
        ),
        EffectKind::ModifyAttacks { attacks } => reading(
            "Extra attacks",
            format!("{attacks:+} attacks each round"),
            "other",
            true,
        ),
        EffectKind::ForceShield {
            mask,
            remaining,
            permanent,
            ..
        } => {
            let suffix = types_suffix(&types(mask));
            let line = if permanent {
                format!("Absorbs damage{suffix}")
            } else {
                format!("Absorbs {remaining} more damage{suffix}")
            };
            reading("Force shield", line, "shield", true)
        }
        EffectKind::BodyFuel => reading(
            "Body fuel",
            "Refills Force points each round".to_owned(),
            "heal",
            true,
        ),
        EffectKind::ForceBody { level } => {
            let (name, share) = match level {
                0 => ("Force body", 50),
                1 => ("Improved Force body", 40),
                _ => ("Master Force body", 30),
            };
            reading(
                name,
                format!("Pays {share}% of each Force power's cost in hit points"),
                "other",
                true,
            )
        }
        EffectKind::PsychicStatic => reading(
            "Psychic static",
            "Cannot use the Force".to_owned(),
            "static",
            false,
        ),
        EffectKind::BlasterDeflectionIncrease { percent: p } => reading(
            "Blaster deflection",
            format!("{p}% more blaster deflection"),
            "other",
            true,
        ),
        EffectKind::BlasterDeflectionDecrease { percent: p } => reading(
            "Blaster deflection down",
            format!("{p}% less blaster deflection"),
            "weakened",
            false,
        ),
        EffectKind::Confused => reading("Confused", "Confused".to_owned(), "confused", false),
    }
}

/// The rank of a glyph in `GLYPH_ORDER` (the last for an unknown one).
fn glyph_rank(glyph: &str) -> usize {
    GLYPH_ORDER
        .iter()
        .position(|g| *g == glyph)
        .unwrap_or(GLYPH_ORDER.len())
}

/// The key of the group effect `e` belongs to.
fn group_key(e: &Effect) -> String {
    if e.spell_id >= 0 {
        format!("s:{}", e.spell_id)
    } else if let Some(l) = e.link {
        format!("l:{l}")
    } else {
        format!("e:{}", e.id)
    }
}

/// The groups of `effects` at tick `now`, sorted: shields first, then harms,
/// then buffs; within each the longer time left first (permanent counts as the
/// longest), then the key. `types` names the damage types of a mask. Names are
/// the readable kind name of the group's most telling effect; a caller may
/// replace them (a power's name) and fill the picture.
#[must_use]
pub fn group_effects(
    effects: &[Effect],
    now: u64,
    types: &dyn Fn(i32) -> Vec<String>,
) -> Vec<EffectGroup> {
    let mut groups: BTreeMap<String, EffectGroup> = BTreeMap::new();
    // The rank of the effect whose name the group carries.
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for e in effects {
        let Some(r) = read_kind(&e.kind, types) else {
            continue;
        };
        let key = group_key(e);
        let g = groups.entry(key.clone()).or_insert_with(|| EffectGroup {
            key: key.clone(),
            spell_id: e.spell_id.max(-1),
            name: String::new(),
            glyph: "other",
            icon: String::new(),
            effect_icon: None,
            good: true,
            permanent: false,
            ticks_left: 0,
            ticks_total: 0,
            shield_left: -1,
            shield_max: -1,
            shield_rows: Vec::new(),
            lines: Vec::new(),
        });
        let rank = glyph_rank(r.glyph);
        let best = named.entry(key).or_insert(usize::MAX);
        if rank < *best || g.name.is_empty() {
            *best = rank.min(*best);
            g.name = r.name.clone();
            g.glyph = r.glyph;
        }
        g.good &= r.good;
        let permanent = e.duration == EffectDuration::Permanent;
        g.permanent |= permanent;
        if !permanent && let Some(expires) = e.expires {
            let left = expires.saturating_sub(now);
            if left > g.ticks_left {
                g.ticks_left = left;
                g.ticks_total = expires.saturating_sub(e.applied).max(left);
            }
        }
        if let EffectKind::ForceShield {
            shield, remaining, ..
        } = e.kind
        {
            g.shield_left = g.shield_left.max(0).saturating_add(remaining);
            g.shield_rows.push(shield);
        }
        if g.effect_icon.is_none() {
            g.effect_icon = e.icon;
        }
        if !g.lines.contains(&r.line) {
            g.lines.push(r.line);
        }
    }
    let mut out: Vec<EffectGroup> = groups.into_values().collect();
    for g in &mut out {
        if g.permanent {
            g.ticks_left = 0;
            g.ticks_total = 0;
        }
    }
    out.sort_by(|a, b| {
        let category = |g: &EffectGroup| {
            if g.shield_left >= 0 {
                0
            } else if g.good {
                2
            } else {
                1
            }
        };
        let left = |g: &EffectGroup| if g.permanent { u64::MAX } else { g.ticks_left };
        category(a)
            .cmp(&category(b))
            .then(left(b).cmp(&left(a)))
            .then(a.key.cmp(&b.key))
    });
    out
}

/// The damage types the force shield `effect` of `effects` soaks; `None` when
/// that effect is gone or is not a force shield.
fn shield_mask(effects: &[Effect], effect: u64) -> Option<i32> {
    effects
        .iter()
        .find(|e| e.id == effect)
        .and_then(|e| match e.kind {
            EffectKind::ForceShield { mask, .. } => Some(mask),
            _ => None,
        })
}

impl Stepper {
    /// The damage types the kept effect `effect` on `holder` soaks when it is
    /// a force shield, else `None` (a script's visual, a beam).
    #[must_use]
    pub fn force_shield_mask(&self, holder: EntityId, effect: u64) -> Option<i32> {
        shield_mask(self.world.effects_of(holder), effect)
    }

    /// The picture of the first of `labels` that has one: an `effecticon.2da`
    /// row of that label, else a `spells.2da` row of that label. Lowercase.
    fn icon_of_labels<S: AsRef<str>>(&self, labels: &[S]) -> Option<String> {
        let usable = |r: &str| !r.trim().is_empty() && r.trim() != "****";
        for label in labels {
            let label = label.as_ref();
            if let Some(row) = self
                .combat_fx
                .effect_icon_rows()
                .find(|row| usable(&row.icon) && row.label.trim().eq_ignore_ascii_case(label))
            {
                return Some(row.icon.trim().to_ascii_lowercase());
            }
            let spell_icon = self.world.rules().and_then(|rules| {
                rules.spells.iter().find_map(|row| {
                    let named = row
                        .label
                        .as_deref()
                        .is_some_and(|l| l.trim().eq_ignore_ascii_case(label));
                    let icon = row.extra.get("iconresref")?.as_deref()?;
                    (named && usable(icon)).then(|| icon.trim().to_ascii_lowercase())
                })
            });
            if spell_icon.is_some() {
                return spell_icon;
            }
        }
        None
    }

    /// The effect groups on creature `index` now (see [`group_effects`]), with
    /// each power's name and each group's picture filled in, the first that
    /// has one: the power's own icon; the `SetEffectIcon` row an effect
    /// carries; the `effecticon.2da` row of the power's own label (an item
    /// power, such as an energy shield or an adrenal, has its icon there and
    /// none in `spells.2da`); the picture of the group's condition
    /// ([`GLYPH_LABELS`]). Empty for an unknown slot.
    #[must_use]
    pub fn active_effects(&self, index: usize) -> Vec<EffectGroup> {
        let Some(id) = self.entity_id(index) else {
            return Vec::new();
        };
        let now = self.current.tick.0;
        let types = |bits: i32| self.damage_type_names(i64::from(bits));
        let mut groups = group_effects(self.world.effects_of(id), now, &types);
        for g in &mut groups {
            // The shield's starting points: the rows' `amount`s, never below
            // what is left.
            let amounts: Option<i32> = g
                .shield_rows
                .iter()
                .map(|&row| self.world.shield_amount(row))
                .try_fold(0i32, |sum, a| Some(sum.saturating_add(a?)));
            if g.shield_left >= 0
                && let Some(total) = amounts.filter(|t| *t > 0)
            {
                g.shield_max = total.max(g.shield_left);
            }
            if g.spell_id >= 0
                && let Some(name) = self.power_name(g.spell_id).filter(|n| !n.trim().is_empty())
            {
                g.name = name;
            }
            let power_icon = (g.spell_id >= 0)
                .then(|| self.power_icon_resref(g.spell_id))
                .flatten()
                .filter(|r| !r.is_empty() && r != "****");
            let row_icon = || {
                g.effect_icon
                    .and_then(|n| self.effect_icon(i64::from(n)))
                    .map(|row| row.icon)
                    .filter(|r| !r.is_empty())
            };
            let item_icon = || {
                let spell = cotoroid_rules::SpellId(u32::try_from(g.spell_id).ok()?);
                let label = self.world.rules()?.spells.get(spell)?.label.clone()?;
                let labels = item_icon_labels(&label);
                self.combat_fx
                    .effect_icon_rows()
                    .find(|row| {
                        !row.icon.trim().is_empty()
                            && labels
                                .iter()
                                .any(|l| row.label.trim().eq_ignore_ascii_case(l))
                    })
                    .map(|row| row.icon.trim().to_ascii_lowercase())
            };
            let condition_icon = || self.icon_of_labels(glyph_labels(g.glyph, g.good));
            g.icon = power_icon
                .or_else(row_icon)
                .or_else(item_icon)
                .or_else(condition_icon)
                .unwrap_or_default();
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_core::effects::remaining::{ShieldRow, ShieldTable};
    use cotoroid_protocol::EntityId;

    use super::super::StepperConfig;
    use super::*;

    fn module_world() -> cotoroid_core::World {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .unwrap()
            .world
    }

    fn no_types(_: i32) -> Vec<String> {
        Vec::new()
    }

    fn effect(id: u64, kind: EffectKind, spell_id: i32, link: Option<u64>) -> Effect {
        Effect {
            id,
            kind,
            creator: None,
            spell_id,
            duration: EffectDuration::Temporary,
            expires: Some(1_000),
            sub_type: 8,
            link,
            source: None,
            applied: 0,
            icon: None,
        }
    }

    fn atk(amount: i32) -> EffectKind {
        EffectKind::AttackIncrease {
            amount,
            modifier_type: 0,
        }
    }

    #[test]
    fn effects_group_by_spell_then_link_then_alone() {
        let effects = [
            effect(1, atk(2), 7, None),
            effect(
                2,
                EffectKind::DefenceIncrease {
                    amount: 2,
                    modify_type: 0,
                    damage_type: 0,
                },
                7,
                Some(2),
            ),
            effect(3, atk(1), -1, Some(3)),
            effect(4, EffectKind::Haste, -1, Some(3)),
            effect(5, EffectKind::Slow, -1, None),
        ];
        let groups = group_effects(&effects, 0, &no_types);
        let keys: Vec<&str> = groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(groups.len(), 3, "{keys:?}");
        assert!(keys.contains(&"s:7") && keys.contains(&"l:3") && keys.contains(&"e:5"));
        let spell = groups.iter().find(|g| g.key == "s:7").unwrap();
        assert_eq!(spell.spell_id, 7);
        assert_eq!(spell.lines, vec!["+2 Attack", "+2 Defence"]);
        assert!(spell.good);
        let linked = groups.iter().find(|g| g.key == "l:3").unwrap();
        assert_eq!(linked.lines.len(), 2);
    }

    #[test]
    fn a_shield_reads_what_it_has_left() {
        let shield = EffectKind::ForceShield {
            shield: 1,
            mask: 0,
            remaining: 18,
            permanent: false,
        };
        let groups = group_effects(&[effect(1, shield, 9, None)], 0, &no_types);
        assert_eq!(groups.len(), 1);
        let g = &groups[0];
        assert_eq!((g.shield_left, g.shield_max), (18, -1));
        assert_eq!(g.glyph, "shield");
        assert!(g.good);
        assert_eq!(g.lines, vec!["Absorbs 18 more damage"]);
        let none = group_effects(&[effect(2, atk(1), -1, None)], 0, &no_types);
        assert_eq!(none[0].shield_left, -1);
    }

    #[test]
    fn only_a_force_shield_has_a_shield_mask() {
        let shield = EffectKind::ForceShield {
            shield: 1,
            mask: 6272,
            remaining: 18,
            permanent: false,
        };
        let effects = [
            effect(1, shield, 9, None),
            effect(2, EffectKind::Visual { vfx: 2041 }, -1, None),
        ];
        assert_eq!(shield_mask(&effects, 1), Some(6272));
        assert_eq!(shield_mask(&effects, 2), None);
        assert_eq!(shield_mask(&effects, 3), None);
    }

    #[test]
    fn a_harm_is_not_good_and_a_mixed_group_is_not_good() {
        let groups = group_effects(
            &[
                effect(1, EffectKind::Poison { poison_type: 0 }, -1, None),
                effect(2, atk(1), 4, None),
                effect(3, EffectKind::Slow, 4, None),
            ],
            0,
            &no_types,
        );
        assert!(groups.iter().all(|g| !g.good), "{groups:?}");
        assert_eq!(
            groups.iter().find(|g| g.key == "e:1").unwrap().glyph,
            "poison"
        );
        // Of a mixed group the more telling effect names it.
        assert_eq!(
            groups.iter().find(|g| g.key == "s:4").unwrap().glyph,
            "slow"
        );
    }

    #[test]
    fn groups_sort_shields_then_harms_then_buffs() {
        let shield = EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 5,
            permanent: false,
        };
        let mut long_buff = effect(4, atk(1), -1, None);
        long_buff.expires = Some(5_000);
        let groups = group_effects(
            &[
                effect(1, atk(1), -1, None),
                long_buff,
                effect(2, EffectKind::Slow, -1, None),
                effect(3, shield, -1, None),
            ],
            0,
            &no_types,
        );
        let keys: Vec<&str> = groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, vec!["e:3", "e:2", "e:4", "e:1"]);
        let again = group_effects(
            &[
                effect(3, shield, -1, None),
                effect(2, EffectKind::Slow, -1, None),
                effect(1, atk(1), -1, None),
                {
                    let mut e = effect(4, atk(1), -1, None);
                    e.expires = Some(5_000);
                    e
                },
            ],
            0,
            &no_types,
        );
        assert_eq!(
            again.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(),
            keys,
            "the order does not depend on the effect list's order"
        );
    }

    #[test]
    fn a_permanent_effect_is_permanent_with_no_time_and_sorts_longest() {
        let mut perm = effect(1, atk(1), -1, None);
        perm.duration = EffectDuration::Permanent;
        perm.expires = None;
        let groups = group_effects(&[effect(2, atk(1), -1, None), perm], 400, &no_types);
        assert_eq!(groups[0].key, "e:1");
        assert!(groups[0].permanent);
        assert_eq!(groups[0].ticks_left, 0);
        assert_eq!(groups[1].ticks_left, 600);
    }

    #[test]
    fn instants_and_visual_only_effects_are_left_out() {
        let groups = group_effects(
            &[
                effect(1, EffectKind::Heal { amount: 5 }, -1, None),
                effect(2, EffectKind::Visual { vfx: 3 }, -1, None),
                effect(
                    3,
                    EffectKind::Beam {
                        vfx: 1,
                        effector: EntityId::new(0, 0),
                        body_part: 0,
                        miss: false,
                    },
                    -1,
                    None,
                ),
                effect(4, EffectKind::State(StateKind::Pushed), -1, None),
                effect(5, EffectKind::Disguise { appearance: 1 }, -1, None),
            ],
            0,
            &no_types,
        );
        assert!(groups.is_empty(), "{groups:?}");
    }

    #[test]
    fn every_shown_kind_has_a_name_and_a_line() {
        let id = EntityId::new(0, 0);
        let kinds = [
            EffectKind::AbilityIncrease {
                ability: 0,
                amount: 2,
            },
            EffectKind::AbilityDecrease {
                ability: 9,
                amount: 2,
            },
            EffectKind::DefenceIncrease {
                amount: 2,
                modify_type: 0,
                damage_type: 0,
            },
            EffectKind::DefenceDecrease {
                amount: 2,
                modify_type: 0,
                damage_type: 0,
            },
            atk(2),
            EffectKind::AttackDecrease {
                amount: 2,
                modifier_type: 0,
            },
            EffectKind::DamageIncrease {
                bonus: 1,
                damage_type: 1,
            },
            EffectKind::DamageDecrease {
                penalty: 1,
                damage_type: 1,
            },
            EffectKind::SaveIncrease {
                save: 0,
                amount: 1,
                save_type: 0,
            },
            EffectKind::SaveDecrease {
                save: 0,
                amount: 1,
                save_type: 0,
            },
            EffectKind::SkillIncrease {
                skill: 0,
                amount: 1,
            },
            EffectKind::SkillDecrease {
                skill: 0,
                amount: 1,
            },
            EffectKind::SpeedIncrease { percent: 20 },
            EffectKind::SpeedDecrease { percent: 20 },
            EffectKind::TemporaryHitPoints {
                amount: 5,
                remaining: 3,
            },
            EffectKind::TemporaryForcePoints {
                amount: 5,
                remaining: 3,
            },
            EffectKind::State(StateKind::Paralyze),
            EffectKind::State(StateKind::Stunned),
            EffectKind::State(StateKind::DroidStun),
            EffectKind::State(StateKind::Sleep),
            EffectKind::State(StateKind::Horrified),
            EffectKind::State(StateKind::CutSceneParalyze),
            EffectKind::State(StateKind::CutSceneStunned),
            EffectKind::State(StateKind::CutSceneHorrified),
            EffectKind::State(StateKind::Choked),
            EffectKind::State(StateKind::Whirlwind),
            EffectKind::Poison { poison_type: 0 },
            EffectKind::Immunity { immunity: 0 },
            EffectKind::DamageResistance {
                damage_type: 1,
                amount: 2,
                limit: 10,
                absorbed: 4,
            },
            EffectKind::DamageReduction {
                amount: 2,
                power: 1,
                limit: 0,
                absorbed: 0,
            },
            EffectKind::DamageImmunityIncrease {
                damage_type: 1,
                percent: 25,
            },
            EffectKind::DamageImmunityDecrease {
                damage_type: 1,
                percent: 25,
            },
            EffectKind::Regenerate {
                amount: 1,
                interval_ticks: 60,
            },
            EffectKind::RegenerateForcePoints {
                amount: 1,
                interval_ticks: 60,
            },
            EffectKind::Haste,
            EffectKind::Slow,
            EffectKind::Concealment { percent: 20 },
            EffectKind::MissChance { percent: 20 },
            EffectKind::AssuredHit,
            EffectKind::AssuredDeflection { returns: 0 },
            EffectKind::Invisibility { invisibility: 0 },
            EffectKind::TrueSeeing,
            EffectKind::SeeInvisible,
            EffectKind::Entangle,
            EffectKind::Frightened,
            EffectKind::ForceResistanceIncrease { value: 5 },
            EffectKind::ForceResistanceDecrease { value: 5 },
            EffectKind::SpellImmunity { power: 1 },
            EffectKind::ModifyAttacks { attacks: 1 },
            EffectKind::ForceShield {
                shield: 0,
                mask: 0,
                remaining: 4,
                permanent: true,
            },
            EffectKind::BodyFuel,
            EffectKind::ForceBody { level: 1 },
            EffectKind::PsychicStatic,
            EffectKind::BlasterDeflectionIncrease { percent: 5 },
            EffectKind::BlasterDeflectionDecrease { percent: 5 },
            EffectKind::Confused,
        ];
        let _ = id;
        for kind in kinds {
            let r = read_kind(&kind, &no_types).unwrap_or_else(|| panic!("{kind:?} is shown"));
            assert!(!r.name.trim().is_empty(), "{kind:?}");
            assert!(!r.line.trim().is_empty(), "{kind:?}");
            assert!(GLYPH_ORDER.contains(&r.glyph), "{kind:?}: {}", r.glyph);
        }
    }

    #[test]
    fn a_stepper_lists_the_groups_of_its_creature() {
        let mut world = module_world();
        world.set_shield_table(ShieldTable::from_rows(vec![ShieldRow {
            damage_flags: 0,
            amount: 30,
            permanent: false,
            visual: None,
        }]));
        let player = world.player().unwrap();
        world
            .test_apply_power_effect(player, atk(3), 600, 5)
            .unwrap();
        world
            .test_apply_effect(
                player,
                EffectKind::Poison { poison_type: 0 },
                EffectDuration::Permanent,
                0,
                None,
            )
            .unwrap();
        world
            .test_apply_effect(
                player,
                EffectKind::ForceShield {
                    shield: 0,
                    mask: 0,
                    remaining: 0,
                    permanent: false,
                },
                EffectDuration::Temporary,
                600,
                None,
            )
            .unwrap();
        let s = Stepper::with_world(world, StepperConfig::new(0));
        let index = s.player_index().unwrap();
        let groups = s.active_effects(index);
        assert_eq!(groups.len(), 3, "{groups:?}");
        assert_eq!(groups[0].glyph, "shield", "a shield comes first");
        assert_eq!(
            (groups[0].shield_left, groups[0].shield_max),
            (30, 30),
            "the row's amount is both what is left and what it started with"
        );
        assert_eq!(groups[1].glyph, "poison", "a harm comes before a buff");
        assert!(groups.iter().all(|g| !g.name.is_empty()));
        assert!(groups[2].ticks_left > 0 && groups[2].ticks_left <= 600);
        assert_eq!(groups[2].ticks_total, 600, "a power applied for 600 ticks");
        assert!(s.active_effects(usize::MAX - 1).is_empty());
    }

    #[test]
    fn every_condition_has_picture_labels() {
        for glyph in GLYPH_ORDER {
            assert!(!glyph_labels(glyph, true).is_empty(), "{glyph}");
            assert!(!glyph_labels(glyph, false).is_empty(), "{glyph}");
        }
        assert_eq!(
            glyph_labels("other", true),
            glyph_labels("strengthened", true)
        );
        assert_eq!(
            glyph_labels("other", false),
            glyph_labels("weakened", false)
        );
        assert!(glyph_labels("no such", true).is_empty());
    }

    #[test]
    fn an_item_power_label_drops_its_grade() {
        assert_eq!(
            item_icon_labels("droid_item_stun_ray_1"),
            ["DROID_ITEM_STUN_RAY_1", "DROID_ITEM_STUN_RAY"]
        );
        assert_eq!(
            item_icon_labels("ITEM_ABILITY_ENERGY_SHIELD"),
            ["ITEM_ABILITY_ENERGY_SHIELD"]
        );
        assert_eq!(item_icon_labels("TRAILING_"), ["TRAILING_"]);
    }

    #[test]
    fn a_timed_group_knows_its_whole_length() {
        let mut e = effect(1, EffectKind::Haste, -1, None);
        e.duration = EffectDuration::Temporary;
        e.applied = 100;
        e.expires = Some(700);
        let mut short = effect(2, EffectKind::Slow, -1, Some(9));
        short.duration = EffectDuration::Temporary;
        short.applied = 0;
        short.expires = Some(300);
        let mut long = effect(3, EffectKind::Slow, -1, Some(9));
        long.duration = EffectDuration::Temporary;
        long.applied = 200;
        long.expires = Some(1_200);
        let groups = group_effects(&[e, short, long], 400, &no_types);
        let haste = groups.iter().find(|g| g.key == "e:1").unwrap();
        assert_eq!((haste.ticks_left, haste.ticks_total), (300, 600));
        let slow = groups.iter().find(|g| g.key == "l:9").unwrap();
        assert_eq!(
            (slow.ticks_left, slow.ticks_total),
            (800, 1_000),
            "the longest-lasting effect gives both"
        );
    }
}
