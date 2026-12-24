// SPDX-License-Identifier: GPL-3.0-or-later

//! The player screens' part of the `CotoroidWorld` node (protocol v21,
//! ADR-0038): the level-up wizard, the character sheet and the
//! journal read the core's queries and send `LevelUp`. Glue only: the stepper
//! holds the calls (`stepper/player_screens.rs`) and the core validates every
//! command and answers every query. The answers carry the table rows, their
//! labels and the strings the core resolved; this file formats nothing about
//! the game.
//!
//! **Actors** are named by a packed handle (`actor`): the entity index in the
//! low 32 bits and the generation in the high 32, because a party member that
//! joined after the scene was built may have no frontend index. `party_members`
//! lists them.
//!
//! **Rows** (`row_dict`): `row`, `label`, `name_ref` (-1 when none), `name`
//! (empty when the core has no string) and `text`, the line a screen shows
//! (the name, else the label, else `row N`).

use cotoroid_protocol::{
    CharacterSheetView, EntityId, JournalTextView, LevelUpClassView, LevelUpFeatNeed,
    LevelUpOptionsView, LevelUpRefusal, RowText,
};
use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::stepper::{
    LevelUpOutcome, Stepper, level_up_choices, level_up_refusal_sentence, row_display,
};

/// The packed handle of `id`.
pub(super) fn pack(id: EntityId) -> i64 {
    (i64::from(id.generation) << 32) | i64::from(id.index)
}

/// The handle a packed number names; `None` for a negative or oversized one.
pub(super) fn unpack(actor: i64) -> Option<EntityId> {
    let index = u32::try_from(actor & 0xFFFF_FFFF).ok()?;
    let generation = u32::try_from(actor >> 32).ok()?;
    Some(EntityId::new(index, generation))
}

fn text(s: &str) -> Variant {
    GString::from(s).to_variant()
}

fn ints(values: &[i32]) -> PackedInt32Array {
    PackedInt32Array::from(values)
}

fn row_dict(row: &RowText) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("row", i64::from(row.row));
    d.set("label", &text(&row.label));
    d.set("name_ref", row.name_ref.map_or(-1, i64::from));
    d.set("name", &text(row.name.as_deref().unwrap_or("")));
    d.set("text", &text(&row_display(row)));
    d
}

fn rows(list: &[RowText]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for r in list {
        out.push(&row_dict(r));
    }
    out
}

fn class_dict(c: &LevelUpClassView) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("class", &row_dict(&c.class).to_variant());
    d.set("held_levels", i64::from(c.held_levels));
    d.set("class_level", i64::from(c.class_level));
    d.set("hit_points", i64::from(c.hit_points));
    d.set("force_points", i64::from(c.force_points));
    d.set("attack_bonus", i64::from(c.attack_bonus));
    d.set("saves", &ints(&c.saves).to_variant());
    d.set("skill_points", i64::from(c.skill_points));
    let mut skills = Array::<VarDictionary>::new();
    for s in &c.skills {
        let mut e = VarDictionary::new();
        e.set("skill", &row_dict(&s.skill).to_variant());
        e.set("class_skill", s.class_skill);
        e.set("ranks", i64::from(s.ranks));
        e.set("cost", i64::from(s.cost));
        e.set("max_rank", i64::from(s.max_rank));
        skills.push(&e);
    }
    d.set("skills", &skills.to_variant());
    d.set("granted_feats", &rows(&c.granted_feats).to_variant());
    d.set("feat_picks", &ints(&c.feat_picks).to_variant());
    let mut feats = Array::<VarDictionary>::new();
    for f in &c.feats {
        let mut e = VarDictionary::new();
        e.set("feat", &row_dict(&f.feat).to_variant());
        e.set("regular", f.regular);
        e.set("bonus", f.bonus);
        if let Some(need) = f.needs {
            e.set("needs", &feat_need_dict(need).to_variant());
        }
        feats.push(&e);
    }
    d.set("feats", &feats.to_variant());
    d.set("power_picks", i64::from(c.power_picks));
    d.set("powers", &rows(&c.powers).to_variant());
    d
}

/// What a greyed feat needs, as `{kind, ...}` for the level-up screen.
fn feat_need_dict(need: LevelUpFeatNeed) -> VarDictionary {
    let mut d = VarDictionary::new();
    match need {
        LevelUpFeatNeed::Level(n) => {
            d.set("kind", &text("level"));
            d.set("value", i64::from(n));
        }
        LevelUpFeatNeed::Ability { ability, minimum } => {
            d.set("kind", &text("ability"));
            d.set("ability", i64::from(ability));
            d.set("minimum", i64::from(minimum));
        }
        LevelUpFeatNeed::AttackBonus(n) => {
            d.set("kind", &text("attack_bonus"));
            d.set("value", i64::from(n));
        }
        LevelUpFeatNeed::Skill(row) => {
            d.set("kind", &text("skill"));
            d.set("row", i64::from(row));
        }
    }
    d
}

fn options_dict(v: &LevelUpOptionsView) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("ok", true);
    d.set("refusal", &text(""));
    d.set("text", &text(""));
    d.set("actor", pack(v.actor));
    d.set("level", i64::from(v.level));
    d.set("new_level", i64::from(v.new_level));
    d.set("ability_points", i64::from(v.ability_points));
    d.set("abilities", &ints(&v.abilities).to_variant());
    let mut classes = Array::<VarDictionary>::new();
    for c in &v.classes {
        classes.push(&class_dict(c));
    }
    d.set("classes", &classes.to_variant());
    d
}

fn refusal_dict(r: LevelUpRefusal) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("ok", false);
    d.set("refusal", &text(cotoroid_core::levelup::refusal_name(r)));
    d.set("text", &text(level_up_refusal_sentence(r)));
    d
}

fn sheet_dict(s: &CharacterSheetView) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("ok", true);
    d.set("actor", pack(s.actor));
    d.set("name", &text(s.name.as_deref().unwrap_or("")));
    let mut classes = Array::<VarDictionary>::new();
    for c in &s.classes {
        let mut e = VarDictionary::new();
        e.set("class", &row_dict(&c.class).to_variant());
        e.set("level", i64::from(c.level));
        classes.push(&e);
    }
    d.set("classes", &classes.to_variant());
    d.set("level", i64::from(s.level));
    d.set("experience", i64::from(s.experience));
    d.set(
        "next_level_experience",
        s.next_level_experience.unwrap_or(-1),
    );
    d.set("pending_level", s.pending_level.map_or(0, i64::from));
    let mut abilities = Array::<VarDictionary>::new();
    for a in &s.abilities {
        let mut e = VarDictionary::new();
        e.set("base", i64::from(a.base));
        e.set("effective", i64::from(a.effective));
        e.set("modifier", i64::from(a.modifier));
        abilities.push(&e);
    }
    d.set("abilities", &abilities.to_variant());
    d.set("hit_points", i64::from(s.hit_points));
    d.set("max_hit_points", i64::from(s.max_hit_points));
    d.set("force_points", i64::from(s.force_points));
    d.set("max_force_points", i64::from(s.max_force_points));
    d.set("defence", i64::from(s.defence));
    d.set("base_attack_bonus", i64::from(s.base_attack_bonus));
    d.set("melee_attack_bonus", i64::from(s.melee_attack_bonus));
    d.set("ranged_attack_bonus", i64::from(s.ranged_attack_bonus));
    d.set("saves", &ints(&s.saves).to_variant());
    let mut skills = Array::<VarDictionary>::new();
    for k in &s.skills {
        let mut e = VarDictionary::new();
        e.set("skill", &row_dict(&k.skill).to_variant());
        e.set("ranks", i64::from(k.ranks));
        e.set("value", i64::from(k.value));
        skills.push(&e);
    }
    d.set("skills", &skills.to_variant());
    d.set("feats", &rows(&s.feats).to_variant());
    let mut powers = Array::<VarDictionary>::new();
    for p in &s.powers {
        let mut e = VarDictionary::new();
        e.set("spell", &row_dict(&p.spell).to_variant());
        e.set("cost", i64::from(p.cost));
        powers.push(&e);
    }
    d.set("powers", &powers.to_variant());
    d.set("alignment", i64::from(s.alignment));
    d.set("mastery", s.mastery.map_or("", |m| m.word()));
    d
}

fn journal_dict(j: &JournalTextView) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("tag", &text(&j.tag));
    d.set("state", i64::from(j.state));
    d.set("priority", j.priority.map_or(-1, i64::from));
    d.set("name_ref", j.name_ref.map_or(-1, i64::from));
    d.set("name", &text(j.name.as_deref().unwrap_or("")));
    d.set("text_ref", j.text_ref.map_or(-1, i64::from));
    d.set("text", &text(j.text.as_deref().unwrap_or("")));
    d.set("ends_quest", j.ends_quest);
    d
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The party in join order, one row each: `actor` (the packed handle every
    /// screen call takes), `entity` (the frontend entity index, -1 when the
    /// scene has none), `tag` (the module's script tag, empty when none),
    /// `leader`, `player`, `alive` and `pending_level` (the level the member's
    /// experience reaches, 0 when none). Empty without a module.
    #[func]
    fn party_members(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        for m in stepper.party_members() {
            let mut d = VarDictionary::new();
            d.set("actor", pack(m.actor));
            d.set("entity", m.index.map_or(-1, |i| saturating_i64(i as u64)));
            d.set("tag", &text(m.tag.as_deref().unwrap_or("")));
            d.set("leader", m.leader);
            d.set("player", m.player);
            d.set("alive", m.alive);
            d.set("pending_level", m.pending_level.map_or(0, i64::from));
            out.push(&d);
        }
        out
    }

    /// The PNG of the portrait of the party member at frontend entity `entity`;
    /// empty when it has none. Its party table template names it, else the
    /// profile's portrait table by its appearance. On the dark side it is the
    /// table's picture for that alignment (`dark_looks.rs`).
    #[func]
    fn member_portrait(&self, entity: i64) -> GString {
        let source = usize::try_from(entity).ok().and_then(|i| {
            let s = self.stepper.as_ref()?;
            Some((s.portrait_source(i)?, s.dark_stage(i)))
        });
        let Some(((template, appearance, player), stage)) = source else {
            return GString::new();
        };
        let resref = self.audio_resources.as_ref().and_then(|resources| {
            template
                .and_then(|t| resources.template_face(&t)?.portrait)
                .or_else(|| resources.portrait_of_appearance(appearance, player))
        });
        self.portrait_path(resref.as_deref(), stage)
    }

    /// The dark look of entity `entity`: 0 (its usual face and portrait) to 4.
    /// A frame that shows a portrait draws it again when this changes.
    #[func]
    fn entity_dark_stage(&self, entity: i64) -> i64 {
        usize::try_from(entity)
            .ok()
            .and_then(|i| Some(self.stepper.as_ref()?.dark_stage(i)))
            .map_or(0, i64::from)
    }

    /// The options of `actor`'s pending level (`Query::LevelUpOptions`).
    /// `ok` true: `actor`, `level`, `new_level`, `ability_points`, `abilities`
    /// (six base scores) and `classes`, one row per class the level may be
    /// taken in (`class` a row, `held_levels`, `class_level`, `hit_points`,
    /// `force_points`, `attack_bonus`, `saves`, `skill_points`, `skills`
    /// (`skill`, `class_skill`, `ranks`, `cost`, `max_rank`), `granted_feats`,
    /// `feat_picks` (regular, bonus), `feats` (`feat`, `regular`, `bonus`),
    /// `power_picks`, `powers`). `ok` false: `refusal` (the core's name) and
    /// `text` (a sentence). The query takes only the actor, so a feat that
    /// needs a pick of the same level is not listed (ADR-0038 decision 2).
    #[func]
    fn level_up_options(&self, actor: i64) -> VarDictionary {
        let (Some(stepper), Some(id)) = (self.stepper.as_ref(), unpack(actor)) else {
            return refusal_dict(LevelUpRefusal::NotACreature);
        };
        match stepper.level_up_options(id) {
            Ok(view) => options_dict(&view),
            Err(r) => refusal_dict(r),
        }
    }

    /// The derived sheet of `actor` (`Query::CharacterSheet`), or an empty
    /// dictionary when `actor` is not a creature with a sheet. Keys: `ok`,
    /// `actor`, `name` (empty for the player), `classes` (`class`, `level`),
    /// `level`, `experience`, `next_level_experience` (-1 at the cap),
    /// `pending_level` (0 when none), `abilities` (six of `base`,
    /// `effective`, `modifier`), `hit_points`, `max_hit_points`,
    /// `force_points`, `max_force_points`, `defence`, `base_attack_bonus`,
    /// `melee_attack_bonus`, `ranged_attack_bonus`, `saves` (three), `skills`
    /// (`skill`, `ranks`, `value`), `feats`, `powers` (`spell`, `cost`) and
    /// `alignment`, and `forms` (v46, KotOR II only: as `forms_of`).
    #[func]
    fn character_sheet(&self, actor: i64) -> VarDictionary {
        let (Some(stepper), Some(id)) = (self.stepper.as_ref(), unpack(actor)) else {
            return VarDictionary::new();
        };
        let Some(sheet) = stepper.character_sheet(id) else {
            return VarDictionary::new();
        };
        let mut d = sheet_dict(&sheet);
        // (v46) The Force forms (KotOR II); the key is absent without them.
        if let Some(forms) = sheet.forms.as_ref() {
            d.set("forms", &self.forms_dict(forms).to_variant());
        }
        d
    }

    /// The journal with its texts (`Query::JournalText`), in the order of the
    /// core's journal (alphabetical by tag): `tag`, `state`, `priority` (-1
    /// when the journal does not define the quest), `name`, `name_ref`,
    /// `text` (the current entry; empty when the journal has none), `text_ref`
    /// and `ends_quest`.
    #[func]
    fn journal_text(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(stepper) = self.stepper.as_ref() {
            for j in stepper.journal_text() {
                out.push(&journal_dict(&j));
            }
        }
        out
    }

    /// Queues `LevelUp` for `actor` (the player or a party member). `class` is
    /// a `classes.2da` row, or -1 for the policy's class; `skills` and
    /// `abilities` are flat pairs (skill row, ranks; ability 0 to 5, points);
    /// `feats` and `powers` are table rows; `fill_automatic` spends what is
    /// left by the automatic policy. Returns the command's id, or -1 when the
    /// arrays are malformed (odd length, a negative count) or there is no
    /// world; nothing is queued then. Read the answer with `level_up_result`.
    #[func]
    #[allow(clippy::too_many_arguments)] // the GDScript call is positional, one array per kind of pick
    fn level_up(
        &mut self,
        actor: i64,
        class: i64,
        skills: PackedInt32Array,
        feats: PackedInt32Array,
        powers: PackedInt32Array,
        abilities: PackedInt32Array,
        fill_automatic: bool,
    ) -> i64 {
        let (Some(stepper), Some(id)) = (self.stepper.as_mut(), unpack(actor)) else {
            return -1;
        };
        let Some(choices) = level_up_choices(
            class,
            skills.as_slice(),
            feats.as_slice(),
            powers.as_slice(),
            abilities.as_slice(),
            fill_automatic,
        ) else {
            return -1;
        };
        saturating_i64(stepper.level_up(id, choices).0)
    }

    /// The answer to `level_up` command `id`: `state` (`pending` until a batch
    /// has run, then `accepted`, `refused`, `rejected` or `superseded`),
    /// `reason` (the core's name of the refusal, for example `bad_ability`)
    /// and `text` (a sentence, empty unless refused).
    #[func]
    fn level_up_result(&self, id: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        let outcome = match (self.stepper.as_ref(), u64::try_from(id)) {
            (Some(stepper), Ok(raw)) => stepper.level_up_outcome(cotoroid_protocol::CommandId(raw)),
            _ => LevelUpOutcome::Pending,
        };
        d.set("state", &text(outcome.state()));
        d.set("reason", &text(&outcome.reason()));
        d.set("text", &text(&outcome.sentence()));
        d
    }

    /// (Level-up help) The description of feat `row` from the talk table;
    /// empty when it has none.
    #[func]
    fn feat_description(&self, row: i64) -> GString {
        self.help(row, Stepper::feat_description)
    }

    /// (Level-up help) The description of skill `row`; empty when none.
    #[func]
    fn skill_description(&self, row: i64) -> GString {
        self.help(row, Stepper::skill_description)
    }

    /// (Level-up help) The description of class `row`; empty when none.
    #[func]
    fn class_description(&self, row: i64) -> GString {
        self.help(row, Stepper::class_description)
    }

    /// (Level-up help) The description of power `spell` (`spells.2da`
    /// `spelldesc`); empty when none.
    #[func]
    fn power_description(&self, spell: i64) -> GString {
        self.help(spell, Stepper::power_description)
    }

    /// (Level-up help) The Force point cost of power `spell`; -1 when the
    /// table has none.
    #[func]
    fn power_cost(&self, spell: i64) -> i64 {
        i32::try_from(spell)
            .ok()
            .and_then(|s| self.stepper.as_ref()?.power_cost(s))
            .map_or(-1, i64::from)
    }

    /// (Level-up help) The key ability of skill `row`, 0 to 5 in the order
    /// Strength, Dexterity, Constitution, Intelligence, Wisdom, Charisma; -1
    /// when the table names none.
    #[func]
    fn skill_key_ability(&self, row: i64) -> i64 {
        i32::try_from(row)
            .ok()
            .and_then(|r| self.stepper.as_ref()?.skill_key_ability(r))
            .map_or(-1, i64::from)
    }

    /// (Level-up help) The names of the feats feat `row` requires
    /// (`prereqfeat1`, `prereqfeat2`); empty when none.
    #[func]
    fn feat_requires(&self, row: i64) -> PackedStringArray {
        let names = i32::try_from(row)
            .ok()
            .and_then(|r| Some(self.stepper.as_ref()?.feat_requires(r)))
            .unwrap_or_default();
        names.iter().map(|n| GString::from(n.as_str())).collect()
    }

    /// (Level-up help) The name of the feat that follows feat `row` in its
    /// chain (`successor`); empty when none.
    #[func]
    fn feat_successor(&self, row: i64) -> GString {
        let name = i32::try_from(row)
            .ok()
            .and_then(|r| self.stepper.as_ref()?.feat_successor(r));
        GString::from(name.as_deref().unwrap_or(""))
    }

    /// **Test-only.** Gives the player `amount` experience at the start of
    /// core tick `tick` (`cotoroid-cli module run --force-xp TICK:AMOUNT`), for
    /// runs whose content gives none. Returns whether it was scheduled.
    #[func]
    fn schedule_force_experience(&mut self, tick: i64, amount: i64) -> bool {
        let (Some(s), Ok(tick), Ok(amount)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            i32::try_from(amount),
        ) else {
            return false;
        };
        s.schedule_force_experience(tick, amount)
    }
}

impl CotoroidWorld {
    /// A description lookup of the stepper for table row `row`, as a string.
    fn help(&self, row: i64, f: fn(&Stepper, i32) -> Option<String>) -> GString {
        let text = i32::try_from(row)
            .ok()
            .and_then(|r| f(self.stepper.as_ref()?, r));
        GString::from(text.as_deref().unwrap_or(""))
    }
}
