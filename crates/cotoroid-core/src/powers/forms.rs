// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II Force forms and lightsaber forms, the bonus Force points and the
//! Force-point cost of a power (`specs/powers.md` section 15).
//!
//! * **Forms**: `spells.2da` rows 258 to 268, the seven
//!   lightsaber forms then the four Force forms. A creature has one current
//!   form ([`CreatureSheet::current_form`], `None` = the original's 0) and
//!   sets it only to a form it knows as a power. A lightsaber form is
//!   active only while a lightsaber is in the right hand.
//! * **Combat**: [`World::form_combat`] is the one place the forms
//!   change an attack: the attacker's form its attack, damage, critical
//!   range, multiplier, confirmation and attacks; the defender's its
//!   defence against this attacker and its deflection.
//!   [`World::apply_form_combat`] lays them on a round's inputs.
//! * **Regeneration**: [`World::form_combat_force_regen`] gives the
//!   in-combat Force recovery base of KotOR II's table.
//! * **Cost**: [`World::forms_power_cost`] is KotOR II's cast cost,
//!   [`force_cost`] its arithmetic.
//! * **Bonus Force points**: signed, never clamped on a set or an
//!   add; the maximum they join is clamped at 0 (`derived.rs`).
//!
//! All of it is KotOR II's: [`GameTraits::force_forms`] and
//! [`GameTraits::force_adjust_cost`] switch it on, so a KotOR I world, whose
//! creatures never have a form, is unchanged. The state lives on the sheet
//! and is saved only when set, so a world that never uses it keeps its bytes.
//!
//! Nothing here names a feat, module or script of the game: the form ids
//! are the numeric rows below, the one place that says so.
//!
//! [`CreatureSheet::current_form`]: crate::creature::CreatureSheet::current_form
//! [`GameTraits::force_forms`]: cotoroid_resources::GameTraits::force_forms
//! [`GameTraits::force_adjust_cost`]: cotoroid_resources::GameTraits::force_adjust_cost

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreEvent, EntityId, FormOption, FormRefusal, FormsView, Modifier, ModifierSource, RejectReason,
};

use crate::alignment::PowerSide;
use crate::combat::rounds::AttackSpec;
use crate::creature::{MAX_GOOD_EVIL, NEUTRAL_GOOD_EVIL};
use crate::effects::rules::AttackEffects;
use crate::world::World;

/// The first form id: a `spells.2da` row.
pub const FORM_FIRST: i32 = 258;
/// Shii-Cho, form I.
pub const SHII_CHO: i32 = 258;
/// Makashi, form II.
pub const MAKASHI: i32 = 259;
/// Soresu, form III.
pub const SORESU: i32 = 260;
/// Ataru, form IV.
pub const ATARU: i32 = 261;
/// Shien, form V.
pub const SHIEN: i32 = 262;
/// Niman, form VI.
pub const NIMAN: i32 = 263;
/// Juyo, form VII.
pub const JUYO: i32 = 264;
/// The last lightsaber form id: these need a lightsaber in the right hand
/// to be active.
pub const LIGHTSABER_FORM_LAST: i32 = JUYO;
/// Force Focus, Force form I.
pub const FORCE_FOCUS: i32 = 265;
/// Force Potency, Force form II.
pub const FORCE_POTENCY: i32 = 266;
/// Force Affinity, Force form III.
pub const FORCE_AFFINITY: i32 = 267;
/// Force Mastery, Force form IV.
pub const FORCE_MASTERY: i32 = 268;
/// The last form id; the ones after [`LIGHTSABER_FORM_LAST`] are Force forms.
pub const FORM_LAST: i32 = FORCE_MASTERY;

/// The bits of a power's form mask, kept as data: the engine reads
/// none of them (`GetSpellFormMask` answers the cell; the shipped
/// scripts' mask branches are inactive).
pub const FORM_MASK_BITS: [i32; 6] = [1, 2, 4, 8, 16, 32];

/// Niman's in-combat Force recovery: this many tenths of the
/// out-of-combat base.
const NIMAN_REGEN_TENTHS: i64 = 3;
/// Force Affinity's: this many tenths of the out-of-combat base.
const AFFINITY_REGEN_TENTHS: i64 = 6;
/// Force Focus adds this to the in-combat base, in thousandths.
const FOCUS_REGEN_MILLI: i64 = 500;

/// (step 7) Force Potency and Force Mastery raise a cost by this
/// single-precision factor.
const FORM_COST_FACTOR: f32 = 1.2;
/// (step 3) Each point of a positive Charisma modifier takes this off
/// an alignment multiplier above 1.
const CHARISMA_COST_STEP: f32 = 0.05;

/// Whether `spell` is a form id.
#[must_use]
pub const fn is_form(spell: i32) -> bool {
    spell >= FORM_FIRST && spell <= FORM_LAST
}

/// Whether `spell` is a lightsaber form.
#[must_use]
pub const fn is_lightsaber_form(spell: i32) -> bool {
    spell >= FORM_FIRST && spell <= LIGHTSABER_FORM_LAST
}

/// What the forms change in one attack of an attacker on a defender.
/// All zero without a form (and always in KotOR I).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormCombat {
    /// The attacker's attack bonus.
    pub attack: i32,
    /// The attacker's melee damage.
    pub damage: i32,
    /// The defender's defence against this attacker.
    pub defence: i32,
    /// The change of the lowest natural d20 that threatens a critical: `+1`
    /// narrows the range by one (never past 20), `-1` widens it (never
    /// below 1).
    pub threat_floor: i32,
    /// Added to the critical multiplier.
    pub multiplier: u32,
    /// Added to the critical confirmation roll.
    pub confirm: i32,
    /// Extra main-hand attacks a round.
    pub extra_main_attacks: u32,
    /// Added to the defender's deflection roll.
    pub deflection: i32,
}

/// The table of the lightsaber forms. `attacker` and `defender` are
/// the *active* lightsaber forms (a right-hand lightsaber already checked);
/// `defender_saber` is whether the defender holds a right-hand lightsaber
/// (Makashi's attack); `primary` is whether the attacker is the defender's
/// current target or last attacker (the defence split).
#[must_use]
pub fn form_terms(
    attacker: Option<i32>,
    defender: Option<i32>,
    defender_saber: bool,
    primary: bool,
) -> FormCombat {
    let mut out = FormCombat::default();
    match attacker {
        Some(SHII_CHO) | Some(NIMAN) => out.attack = 1,
        Some(MAKASHI) => {
            out.attack = if defender_saber { 3 } else { 0 };
            out.damage = 3;
        }
        Some(SORESU) => out.threat_floor = 1,
        Some(ATARU) => out.threat_floor = -1,
        Some(SHIEN) => {
            out.attack = 2;
            out.multiplier = 1;
        }
        Some(JUYO) => {
            out.confirm = 4;
            out.extra_main_attacks = 1;
        }
        _ => {}
    }
    let (defence, deflection) = match defender {
        Some(SHII_CHO) => (if primary { 0 } else { 3 }, 0),
        Some(MAKASHI) => (0, -5),
        Some(SORESU) => (if primary { 2 } else { 0 }, 4),
        Some(ATARU) => (if primary { 3 } else { -2 }, -4),
        Some(SHIEN) => (if primary { -5 } else { 0 }, 2),
        Some(NIMAN) => (1, 1),
        Some(JUYO) => (if primary { -2 } else { -4 }, 0),
        _ => (0, 0),
    };
    out.defence = defence;
    out.deflection = deflection;
    out
}

/// The threat width (`critthreat`: naturals `21 - n ..= 20` threaten)
/// after moving its lowest face by `floor`: up one only while it is below
/// 20, down one only while it is above 1.
#[must_use]
pub fn shifted_threat(threat: i32, floor: i32) -> i32 {
    let lowest = 21 - threat.clamp(1, 20);
    let lowest = match floor.signum() {
        1 if lowest < 20 => lowest + 1,
        -1 if lowest > 1 => lowest - 1,
        _ => lowest,
    };
    21 - lowest
}

/// `forceadjust.2da` (step 2): the cost multipliers of a light power
/// (`GoodCost`) and a dark one (`EvilCost`) by alignment bin, `GoodEvil /
/// 10` (0 to 10). Content, read again on a load and a restore, never saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ForceAdjust {
    rows: Vec<(Option<f32>, Option<f32>)>,
}

impl ForceAdjust {
    /// Reads the table; a missing column or a cell that does not parse is
    /// `None` (the multiplier stays 1).
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let cell = |row: usize, column: &str| -> Option<f32> {
            let v: f32 = table.cell_by_name(row, column)?.trim().parse().ok()?;
            v.is_finite().then_some(v)
        };
        Self {
            rows: (0..table.row_count())
                .map(|r| (cell(r, "GoodCost"), cell(r, "EvilCost")))
                .collect(),
        }
    }

    /// The multiplier of a power of `side` in alignment bin `bin`; `None`
    /// for a neutral power, a missing row or a blank cell.
    #[must_use]
    pub fn multiplier(&self, side: PowerSide, bin: i32) -> Option<f32> {
        let (good, evil) = *self.rows.get(usize::try_from(bin).ok()?)?;
        match side {
            PowerSide::Light => good,
            PowerSide::Dark => evil,
            PowerSide::Neutral => None,
        }
    }
}

/// The cast cost arithmetic. `base` is the table's `forcepoints`;
/// `multiplier` the `forceadjust.2da` cell for a party member's light or
/// dark power (`None`: 1); `charisma` the caster's signed Charisma modifier;
/// `good_evil` its alignment; `room_force` the room's Force rating;
/// `potency` whether its current form is Force Potency or Force Mastery.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn force_cost(
    base: i32,
    multiplier: Option<f32>,
    charisma: i32,
    good_evil: i32,
    room_force: i32,
    potency: bool,
) -> i32 {
    // Step 1: a free power is free, nothing else applies.
    if base <= 0 {
        return 0;
    }
    // Steps 2 and 3: the alignment multiplier, eased by Charisma.
    let mut mult = multiplier.unwrap_or(1.0);
    if mult > 1.0 && charisma > 0 {
        mult = (mult - charisma as f32 * CHARISMA_COST_STEP).max(1.0);
    }
    // Step 4: truncated toward zero (`as` truncates and saturates).
    let mut cost = (base as f32 * mult) as i32;
    // Step 5: the room's rating, by alignment bin.
    let bin = good_evil.clamp(0, MAX_GOOD_EVIL) / 10;
    let room = room_force / 20;
    if bin >= 6 {
        cost = cost.saturating_sub(room);
    } else if bin < 5 {
        cost = cost.saturating_add(room);
    }
    // Step 6: at least one.
    cost = cost.max(1);
    // Step 7: Force Potency and Force Mastery.
    if potency {
        cost = (cost as f32 * FORM_COST_FACTOR) as i32;
    }
    cost
}

/// How a cast is paid: the Force points and the hit points that
/// together make its evaluated cost. Both 0 for a free power.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CostSplit {
    /// Paid from the Force points (temporary ones first, ADR-0026).
    pub force: i32,
    /// Paid from the hit points (`EffectForceBody`); 0 without one.
    pub vitality: i32,
}

impl World {
    /// The base Force point cost of power row `spell`, no
    /// modifiers: the table's `forcepoints`; 0 for a row the table lacks or
    /// a blank cell.
    #[must_use]
    pub fn spell_base_force_cost(&self, spell: i32) -> i32 {
        self.power(spell).map_or(0, |p| p.cost)
    }

    /// The form mask of power row `spell`; 0 for none.
    #[must_use]
    pub fn spell_form_mask(&self, spell: i32) -> i32 {
        self.power(spell).map_or(0, |p| p.form_mask)
    }

    /// What the caster of the cast now running pays for it:
    /// the cost of [`Self::power_for`]; 0 outside a cast. The cast is the
    /// running impact script's, else the calling creature's cast in
    /// progress.
    #[must_use]
    pub fn spell_force_cost_now(&self, caller: Option<EntityId>) -> i32 {
        let (spell, caster) = match self.running_spell() {
            Some(s) => (Some(s.spell), s.caster.or(caller)),
            None => (
                caller.and_then(|c| self.caster_record(c)?.current_spell),
                caller,
            ),
        };
        match (spell, caster) {
            (Some(spell), Some(caster)) => self.power_for(caster, spell).map_or(0, |p| p.cost),
            _ => 0,
        }
    }

    /// KotOR II's cost of a power of `base` points and `side` to
    /// `caster` ([`force_cost`]): a party member's light or dark power reads
    /// `forceadjust.2da` by its alignment bin (the table missing: 1), its
    /// effective Charisma modifier eases a multiplier above 1, the room's
    /// Force rating under it shifts the cost, and Force Potency or Force
    /// Mastery as its current form raises it by a fifth.
    #[must_use]
    pub(crate) fn forms_power_cost(&self, caster: EntityId, base: i32, side: PowerSide) -> i32 {
        if base <= 0 {
            return 0;
        }
        let good_evil = self
            .sheet(caster)
            .map_or(NEUTRAL_GOOD_EVIL, |s| s.good_evil);
        let party = self.control.in_party(caster) || self.player() == Some(caster);
        let multiplier = if party {
            self.force_adjust
                .as_deref()
                .and_then(|t| t.multiplier(side, good_evil.clamp(0, MAX_GOOD_EVIL) / 10))
        } else {
            None
        };
        // The Charisma term only acts on a multiplier above 1: the derived
        // view is read only then.
        let charisma = if multiplier.is_some_and(|m| m > 1.0) {
            self.derived(caster).map_or(0, |d| d.values.modifiers.cha)
        } else {
            0
        };
        let potency = self.game.traits().force_forms
            && matches!(
                self.current_form(caster),
                Some(FORCE_POTENCY | FORCE_MASTERY)
            );
        force_cost(
            base,
            multiplier,
            charisma,
            good_evil,
            self.room_force_rating(caster),
            potency,
        )
    }

    /// (provisional) How a cast of evaluated cost `cost` is
    /// paid by `caster` ([`CostSplit`]): in Force points alone without an
    /// `EffectForceBody`; with one, [`force_body_percent`] of the cost
    /// (truncated toward zero) in hit points, so far as they can pay it
    /// leaving 1 (the ordinary hit points only, the temporary ones neither
    /// counted nor spent), the rest in Force points. A cost of 0 or less
    /// stays free; the strongest effect counts.
    ///
    /// [`force_body_percent`]: crate::effects::kind::force_body_percent
    #[must_use]
    pub fn force_cost_split(&self, caster: EntityId, cost: i32) -> CostSplit {
        if cost <= 0 {
            return CostSplit::default();
        }
        let Some(percent) = self
            .force_body_level(caster)
            .and_then(crate::effects::kind::force_body_percent)
        else {
            return CostSplit {
                force: cost,
                vitality: 0,
            };
        };
        let wanted = i32::try_from(i64::from(cost) * i64::from(percent) / 100).unwrap_or(0);
        let ordinary = self.sheet(caster).map_or(0, |s| {
            s.hit_points
                .saturating_sub(self.effects.temporary_hit_points(caster))
        });
        let vitality = wanted.min(ordinary.saturating_sub(1).max(0));
        CostSplit {
            force: cost - vitality,
            vitality,
        }
    }

    /// [`Self::force_cost_split`] of what `caster` pays for `spell`
    /// ([`Self::power_for`]'s cost); free for a row the table lacks.
    #[must_use]
    pub fn power_cost_split(&self, caster: EntityId, spell: i32) -> CostSplit {
        self.force_cost_split(caster, self.power_for(caster, spell).map_or(0, |p| p.cost))
    }

    /// Takes `amount` hit points off `id` as the vitality share of a
    /// cast: never below 1, no damage reduction, saving throw, source, hook
    /// or interruption, and the temporary hit points stay. Counted in the
    /// power stats. Returns what was taken.
    pub fn pay_vitality(&mut self, id: EntityId, amount: i32) -> i32 {
        if amount <= 0 {
            return 0;
        }
        let temporary = self.effects.temporary_hit_points(id);
        let Some(s) = self.sheet_mut(id) else {
            return 0;
        };
        let take = amount.min(
            s.hit_points
                .saturating_sub(temporary)
                .saturating_sub(1)
                .max(0),
        );
        s.hit_points -= take;
        self.power_stats_mut().vitality_spent += i64::from(take);
        take
    }

    /// Installs `forceadjust.2da` (module loading, tests).
    #[doc(hidden)]
    pub fn set_force_adjust_table(&mut self, table: Option<ForceAdjust>) {
        self.force_adjust = table.map(std::sync::Arc::new);
    }

    /// The bonus Force points of `id`; 0 for a creature without
    /// a sheet. Signed.
    #[must_use]
    pub fn bonus_force_points(&self, id: EntityId) -> i32 {
        self.sheet(id).map_or(0, |s| s.bonus_force_points)
    }

    /// Sets the bonus pool: any signed value, unclamped (the
    /// maximum it joins is clamped at 0). Current points are not filled by
    /// a rise and are cut to the new maximum by a fall. `false`
    /// for a creature without a sheet. (v46, ADR-0066) The player's
    /// own character gets [`CoreEvent::BonusForcePointsChanged`] when the
    /// value changes.
    pub fn set_bonus_force_points(&mut self, id: EntityId, points: i32) -> bool {
        let old = self.bonus_force_points(id);
        if !self.store_bonus_force_points(id, points) {
            return false;
        }
        self.bonus_force_points_notice(id, points.saturating_sub(old));
        true
    }

    /// Adds to the bonus pool (a negative amount takes away,
    /// below 0 too). The player's own character gets
    /// [`CoreEvent::BonusForcePointsChanged`] for an amount other than 0.
    pub fn add_bonus_force_points(&mut self, id: EntityId, points: i32) -> bool {
        let now = self.bonus_force_points(id);
        if !self.store_bonus_force_points(id, now.saturating_add(points)) {
            return false;
        }
        self.bonus_force_points_notice(id, points);
        true
    }

    fn store_bonus_force_points(&mut self, id: EntityId, points: i32) -> bool {
        let Some(sheet) = self.sheet_mut(id) else {
            return false;
        };
        sheet.bonus_force_points = points;
        let max = self.max_force(id);
        if let Some(s) = self.sheet_mut(id) {
            s.force_points = s.force_points.min(max);
        }
        true
    }

    /// (v46, ADR-0066) "Bonus Force points gained" or
    /// "lost" for a player-created character: the module's own player
    /// character (a companion the player has switched to is not one,
    /// provisional). Nothing for a `change` of 0: the original prints
    /// "gained" for an amount of exactly 0 and Cotoroid deliberately does
    /// not.
    fn bonus_force_points_notice(&mut self, id: EntityId, change: i32) {
        if change == 0 || !self.module_view().is_some_and(|v| v.player == id) {
            return;
        }
        let bonus = self.bonus_force_points(id);
        let tick = self.tick;
        self.out.push(CoreEvent::BonusForcePointsChanged {
            tick,
            creature: id,
            bonus,
            change,
        });
    }

    /// The creature's current form, if any (`None` is the
    /// original's 0).
    #[must_use]
    pub fn current_form(&self, id: EntityId) -> Option<i32> {
        self.sheet(id)?.current_form
    }

    /// Sets the current form: only a form id the creature has
    /// acquired as a power (`spells.2da` row on its known list). `false`
    /// (and nothing changes) otherwise. One slot: a new form replaces the
    /// old, lightsaber and Force forms alike. (v46, ADR-0066) A change of the
    /// stored form sends [`CoreEvent::FormChanged`]; setting the form that
    /// is current sends nothing.
    pub fn set_current_form(&mut self, id: EntityId, form: i32) -> bool {
        if !is_form(form) || !self.knows_power(id, form) {
            return false;
        }
        let Some(s) = self.sheet_mut(id) else {
            return false;
        };
        let before = s.current_form.replace(form);
        if before != Some(form) {
            let tick = self.tick;
            self.out.push(CoreEvent::FormChanged {
                tick,
                creature: id,
                form: Some(form),
            });
        }
        true
    }

    /// (v46, ADR-0066) `CoreCommand::SetForm`: a party member's current
    /// form, set from the screen.
    ///
    /// # Errors
    ///
    /// `UnknownEntity`, `NotInParty`, or `CannotSetForm` (the game has no
    /// forms, the number is not a form, or the creature does not know it).
    pub(crate) fn command_set_form(
        &mut self,
        creature: EntityId,
        form: i32,
    ) -> Result<(), RejectReason> {
        if self.sheet(creature).is_none() {
            return Err(RejectReason::UnknownEntity);
        }
        if !self.control.in_party(creature) {
            return Err(RejectReason::NotInParty);
        }
        if !self.game.traits().force_forms {
            return Err(RejectReason::CannotSetForm(FormRefusal::NoForms));
        }
        if !is_form(form) {
            return Err(RejectReason::CannotSetForm(FormRefusal::NotAForm));
        }
        if !self.set_current_form(creature, form) {
            return Err(RejectReason::CannotSetForm(FormRefusal::NotKnown));
        }
        Ok(())
    }

    /// (v46, ADR-0066) The forms of `id` for a frontend: `Some` only while
    /// [`cotoroid_resources::GameTraits::force_forms`] is on and the
    /// creature knows at least one form as a power.
    #[must_use]
    pub fn forms_view(&self, id: EntityId) -> Option<FormsView> {
        if !self.game.traits().force_forms {
            return None;
        }
        let rules = self.rules.as_deref();
        let talk = self.talk.as_deref();
        let known: Vec<FormOption> = self
            .known_powers(id)
            .into_iter()
            .filter(|p| is_form(*p))
            .map(|id_form| {
                let text = crate::player_screens::power_row_text(rules, talk, id_form);
                let lightsaber = is_lightsaber_form(id_form);
                let icon = u32::try_from(id_form)
                    .ok()
                    .and_then(|s| rules?.spells.get(cotoroid_rules::SpellId(s)))
                    .and_then(|r| r.extra.get("iconresref"))
                    .and_then(|c| c.as_deref())
                    .map(|c| c.trim().to_ascii_lowercase())
                    .unwrap_or_default();
                FormOption {
                    id: id_form,
                    name: text.name.unwrap_or(text.label),
                    icon,
                    lightsaber,
                    usable: !lightsaber || self.holds_right_hand_lightsaber(id),
                }
            })
            .collect();
        if known.is_empty() {
            return None;
        }
        let current = self.current_form(id);
        Some(FormsView {
            current,
            active: current.is_some_and(|f| self.is_form_active(id, f)),
            known,
        })
    }

    /// Whether `form` is the creature's current form and, for a
    /// lightsaber form, a lightsaber is in its right hand. A Force form
    /// needs no weapon. Armour is not checked.
    #[must_use]
    pub fn is_form_active(&self, id: EntityId, form: i32) -> bool {
        is_form(form)
            && self.current_form(id) == Some(form)
            && (!is_lightsaber_form(form) || self.holds_right_hand_lightsaber(id))
    }

    /// The form of `id` the engine's rules read: its current form while
    /// [`cotoroid_resources::GameTraits::force_forms`] is on and the form is
    /// active.
    fn active_form(&self, id: EntityId) -> Option<i32> {
        if !self.game.traits().force_forms {
            return None;
        }
        self.current_form(id)
            .filter(|f| self.is_form_active(id, *f))
    }

    /// Whether `attacker` is `defender`'s primary opponent: the
    /// target of the attack at the front of the defender's queue, or, when
    /// it attacks no one, the last creature that attacked it.
    fn primary_opponent(&self, defender: EntityId, attacker: EntityId) -> bool {
        match self.attempted_attack_target(defender) {
            Some(target) => target == attacker,
            None => self
                .combatant(defender)
                .and_then(|c| c.last_attacker)
                .is_some_and(|a| a == attacker),
        }
    }

    /// What the forms change in an attack of `attacker` on
    /// `defender` ([`form_terms`]). All zero in KotOR I and for creatures
    /// without an active lightsaber form.
    #[must_use]
    pub fn form_combat(&self, attacker: EntityId, defender: EntityId) -> FormCombat {
        if !self.game.traits().force_forms {
            return FormCombat::default();
        }
        let saber = |id| self.active_form(id).filter(|f| is_lightsaber_form(*f));
        let (a, d) = (saber(attacker), saber(defender));
        if a.is_none() && d.is_none() {
            return FormCombat::default();
        }
        form_terms(
            a,
            d,
            self.holds_right_hand_lightsaber(defender),
            d.is_some() && self.primary_opponent(defender, attacker),
        )
    }

    /// What the current form of `id` adds to its own attacks, if a
    /// lightsaber were in its right hand or not (`saber`): the item screens'
    /// figures, with no defender named.
    pub(crate) fn form_terms_with(&self, id: EntityId, saber: bool) -> FormCombat {
        if !self.game.traits().force_forms || !saber {
            return FormCombat::default();
        }
        let form = self.current_form(id).filter(|f| is_lightsaber_form(*f));
        form_terms(form, None, false, false)
    }

    /// Lays [`Self::form_combat`] on a round's inputs: the attack
    /// bonus on every attack, the melee damage on every melee attack, the
    /// threat range and multiplier on every weapon, Juyo's extra main-hand
    /// attacks after the main hand's (copies of its first), the defence
    /// term on the defence and the deflection and confirmation terms on the
    /// effects. The terms are recorded under `AttackMode` (a form source
    /// needs a protocol change). Nothing changes without a form.
    pub(crate) fn apply_form_combat(
        &self,
        attacker: EntityId,
        defender: EntityId,
        specs: &mut Vec<AttackSpec>,
        defence: &mut Vec<Modifier>,
        fx: &mut AttackEffects,
    ) {
        let f = self.form_combat(attacker, defender);
        if f == FormCombat::default() {
            return;
        }
        if f.extra_main_attacks > 0
            && let Some(first) = specs.iter().find(|s| !s.off_hand).cloned()
        {
            let at = specs.iter().filter(|s| !s.off_hand).count();
            for _ in 0..f.extra_main_attacks {
                specs.insert(at, first.clone());
            }
        }
        let term = |value| Modifier {
            source: ModifierSource::AttackMode,
            value,
        };
        for spec in specs.iter_mut() {
            if f.attack != 0 {
                spec.bonus.push(term(f.attack));
            }
            if f.damage != 0 && !spec.weapon.ranged {
                spec.damage.push(term(f.damage));
            }
            spec.weapon.threat = shifted_threat(spec.weapon.threat, f.threat_floor);
            spec.weapon.multiplier = spec.weapon.multiplier.saturating_add(f.multiplier);
        }
        if f.defence != 0 {
            defence.push(term(f.defence));
        }
        fx.deflection = fx.deflection.map(|d| d.saturating_add(f.deflection));
        fx.confirm_bonus = fx.confirm_bonus.saturating_add(f.confirm);
    }

    /// The in-combat Force recovery base (thousandths) of `id` under
    /// KotOR II's table: Niman (with a right-hand lightsaber) 0.3 of the
    /// out-of-combat base, Force Affinity 0.6 of it, Force Focus the
    /// in-combat base plus 0.5; any other creature the in-combat base.
    #[must_use]
    pub fn form_combat_force_regen(
        &self,
        id: EntityId,
        out_of_combat_milli: i64,
        in_combat_milli: i64,
    ) -> i64 {
        match self.active_form(id) {
            Some(NIMAN) => out_of_combat_milli.saturating_mul(NIMAN_REGEN_TENTHS) / 10,
            Some(FORCE_AFFINITY) => out_of_combat_milli.saturating_mul(AFFINITY_REGEN_TENTHS) / 10,
            Some(FORCE_FOCUS) => in_combat_milli.saturating_add(FOCUS_REGEN_MILLI),
            _ => in_combat_milli,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_ranges() {
        assert!(!is_form(257) && is_form(258) && is_form(268) && !is_form(269));
        assert!(is_lightsaber_form(258) && is_lightsaber_form(264) && !is_lightsaber_form(265));
    }

    #[test]
    fn the_attacker_terms_of_each_form() {
        let a = |f, saber| form_terms(Some(f), None, saber, false);
        assert_eq!(a(SHII_CHO, false).attack, 1);
        assert_eq!((a(MAKASHI, true).attack, a(MAKASHI, true).damage), (3, 3));
        assert_eq!(
            (a(MAKASHI, false).attack, a(MAKASHI, false).damage),
            (0, 3),
            "Makashi's attack needs a saber facing it"
        );
        assert_eq!(a(SORESU, false).threat_floor, 1);
        assert_eq!(a(ATARU, false).threat_floor, -1);
        assert_eq!((a(SHIEN, false).attack, a(SHIEN, false).multiplier), (2, 1));
        assert_eq!(a(NIMAN, false).attack, 1);
        let j = a(JUYO, false);
        assert_eq!((j.confirm, j.extra_main_attacks, j.attack), (4, 1, 0));
        assert_eq!(a(FORCE_FOCUS, true), FormCombat::default());
        assert_eq!(form_terms(None, None, true, true), FormCombat::default());
    }

    #[test]
    fn the_defender_terms_split_by_the_primary_opponent() {
        let d = |f, primary| {
            let t = form_terms(None, Some(f), true, primary);
            (t.defence, t.deflection)
        };
        assert_eq!((d(SHII_CHO, true), d(SHII_CHO, false)), ((0, 0), (3, 0)));
        assert_eq!((d(MAKASHI, true), d(MAKASHI, false)), ((0, -5), (0, -5)));
        assert_eq!((d(SORESU, true), d(SORESU, false)), ((2, 4), (0, 4)));
        assert_eq!((d(ATARU, true), d(ATARU, false)), ((3, -4), (-2, -4)));
        assert_eq!((d(SHIEN, true), d(SHIEN, false)), ((-5, 2), (0, 2)));
        assert_eq!((d(NIMAN, true), d(NIMAN, false)), ((1, 1), (1, 1)));
        assert_eq!((d(JUYO, true), d(JUYO, false)), ((-2, 0), (-4, 0)));
    }

    #[test]
    fn the_threat_floor_moves_one_face_within_1_to_20() {
        // Width 2 (19-20): Soresu 20 only, Ataru 18-20.
        assert_eq!(shifted_threat(2, 1), 1);
        assert_eq!(shifted_threat(2, -1), 3);
        // Width 1 (20 only): Soresu cannot narrow it.
        assert_eq!(shifted_threat(1, 1), 1);
        // Width 20 (1-20): Ataru cannot widen it.
        assert_eq!(shifted_threat(20, -1), 20);
        assert_eq!(shifted_threat(5, 0), 5);
    }

    #[test]
    fn the_cost_steps() {
        // Base 0: 0 whatever else (no minimum of 1, no room, no Potency).
        assert_eq!(force_cost(0, Some(2.0), 0, 0, 100, true), 0);
        // No multiplier, neutral bin 5, no room: the base.
        assert_eq!(force_cost(20, None, 0, 55, 0, false), 20);
        // A multiplier 1.5 eased by Charisma +4 to 1.3: 20 x 1.3 = 26.
        assert_eq!(force_cost(20, Some(1.5), 4, 55, 0, false), 26);
        // Charisma never takes it below 1.0, and only acts above 1.0.
        assert_eq!(force_cost(20, Some(1.1), 10, 55, 0, false), 20);
        assert_eq!(force_cost(20, Some(0.5), 10, 55, 0, false), 10);
        // A negative Charisma modifier does nothing.
        assert_eq!(force_cost(20, Some(1.5), -2, 55, 0, false), 30);
        // Truncated: 7 x 1.25 = 8.75 -> 8.
        assert_eq!(force_cost(7, Some(1.25), 0, 55, 0, false), 8);
        // The room: light (60+) subtracts rating / 20, dark (<50) adds it,
        // 50..59 unchanged; the division truncates toward zero.
        assert_eq!(force_cost(20, None, 0, 60, 45, false), 18);
        assert_eq!(force_cost(20, None, 0, 49, 45, false), 22);
        assert_eq!(force_cost(20, None, 0, 59, 45, false), 20);
        assert_eq!(force_cost(20, None, 0, 100, -39, false), 21);
        assert_eq!(force_cost(20, None, 0, 0, -39, false), 19);
        // At least 1 before Potency.
        assert_eq!(force_cost(2, None, 0, 100, 200, false), 1);
        assert_eq!(force_cost(2, None, 0, 100, 200, true), 1, "1 x 1.2 = 1");
        // Potency/Mastery: x1.2 truncated.
        assert_eq!(force_cost(20, None, 0, 55, 0, true), 24);
        assert_eq!(force_cost(7, None, 0, 55, 0, true), 8);
    }

    #[test]
    fn the_adjust_table_reads_by_bin_and_side() {
        let mut t = TwoDa::new(vec!["GoodCost".into(), "EvilCost".into()]);
        t.push_row(vec![Some("2.0".into()), Some("0.5".into())]);
        t.push_row(vec![Some("****".into()), Some("x".into())]);
        let a = ForceAdjust::from_twoda(&t);
        assert_eq!(a.multiplier(PowerSide::Light, 0), Some(2.0));
        assert_eq!(a.multiplier(PowerSide::Dark, 0), Some(0.5));
        assert_eq!(a.multiplier(PowerSide::Neutral, 0), None);
        assert_eq!(a.multiplier(PowerSide::Light, 1), None);
        assert_eq!(a.multiplier(PowerSide::Light, 5), None);
        assert_eq!(a.multiplier(PowerSide::Light, -1), None);
    }
}
