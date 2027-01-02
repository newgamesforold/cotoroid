// SPDX-License-Identifier: GPL-3.0-or-later

//! The player screens in the stepper (protocol v21, ADR-0038):
//! the level-up wizard, the character sheet and the journal. Engine-free, like
//! the rest of the stepper; `world/player_screens_api.rs` forwards these calls
//! to GDScript.
//!
//! * The three screens read the core's pure queries ([`Query::LevelUpOptions`],
//!   [`Query::CharacterSheet`], [`Query::JournalText`]) and send one command,
//!   [`CoreCommand::LevelUp`]. The core validates the command with the checks
//!   the options query is built from; nothing here decides an outcome. A
//!   refusal comes back as [`LevelUpOutcome::Refused`] with the core's
//!   [`LevelUpRefusal`], and nothing is applied locally.
//! * **Holding the world** is not done here: a screen sets the same flag the
//!   inventory and store panels use ([`Stepper::set_inventory_open`]), and
//!   [`Stepper::advance`] stands still while it is set and the hold is on
//!   (`stepper/party_screen.rs`). `LevelUp` is admissible while paused
//!   (`CoreCommand::admissible_while_paused`), so the held clock applies it at
//!   the current tick without time passing.
//! * The party for the sheet's member selector is the control view's party
//!   ([`Stepper::party_members`]); each member's pending level comes from
//!   [`Query::CharacterStatus`].
//! * **Limits of the options query** (ADR-0038 decision 2): it takes only the
//!   actor, so it cannot see the screen's pending picks. A feat whose
//!   prerequisite is a skill rank or a feat picked in the same level is not
//!   offered until the next level. The screen keeps its own counts (points,
//!   caps, picks left) so it never sends a pick the options rule out.

use cotoroid_protocol::{
    CharacterSheetView, CharacterStatusView, CommandId, CommandOutcome, CoreCommand, EntityId,
    JournalTextView, LevelUpChoices, LevelUpOptionsView, LevelUpRefusal, Query, QueryResult,
    RejectReason, RowText,
};

use super::Stepper;

/// One member of the party, as the sheet's selector lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyMember {
    /// The creature.
    pub actor: EntityId,
    /// Its frontend entity index, when the scene has one for it.
    pub index: Option<usize>,
    /// Its script tag, when the module names one.
    pub tag: Option<String>,
    /// The leader of the party now.
    pub leader: bool,
    /// The player character.
    pub player: bool,
    /// Whether it is alive.
    pub alive: bool,
    /// The level its experience reaches, when higher than its hit dice.
    pub pending_level: Option<u32>,
}

/// What became of a `LevelUp` command the screen sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelUpOutcome {
    /// No result yet (the command waits for the next batch).
    Pending,
    /// The core took the level.
    Taken,
    /// The core refused the picks or the state; nothing changed.
    Refused(LevelUpRefusal),
    /// The core refused the command before the level checks (the actor is
    /// not in the party, not an entity, a lock or a context forbids it).
    Rejected(RejectReason),
    /// A later command of the batch took its place.
    Superseded,
}

impl LevelUpOutcome {
    /// `pending`, `accepted`, `refused`, `rejected` or `superseded`.
    #[must_use]
    pub const fn state(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Taken => "accepted",
            Self::Refused(_) => "refused",
            Self::Rejected(_) => "rejected",
            Self::Superseded => "superseded",
        }
    }

    /// The core's stable name of the refusal (`bad_ability`), or of the
    /// rejection (`not_in_party`); empty for the other outcomes.
    #[must_use]
    pub fn reason(&self) -> String {
        match self {
            Self::Refused(r) => cotoroid_core::levelup::refusal_name(*r).to_owned(),
            Self::Rejected(r) => super::reject_name(*r),
            _ => String::new(),
        }
    }

    /// A sentence for the screen; empty while pending or after success.
    #[must_use]
    pub fn sentence(&self) -> String {
        match self {
            Self::Pending | Self::Taken => String::new(),
            Self::Refused(r) => format!("{} ({})", level_up_refusal_sentence(*r), self.reason()),
            Self::Rejected(_) => format!("The command was refused ({}).", self.reason()),
            Self::Superseded => "Another command took its place.".to_owned(),
        }
    }
}

/// The sentence the screen shows for a core refusal of `LevelUp`.
#[must_use]
pub const fn level_up_refusal_sentence(r: LevelUpRefusal) -> &'static str {
    match r {
        LevelUpRefusal::NotACreature => "This character has no sheet.",
        LevelUpRefusal::Dead => "This character is dead.",
        LevelUpRefusal::NoRules => "This world has no rules tables.",
        LevelUpRefusal::AtLevelCap => "This character is at the highest level.",
        LevelUpRefusal::NoPendingLevel => "No level is waiting for this character.",
        LevelUpRefusal::BadClass => "That class cannot take this level.",
        LevelUpRefusal::BadSkill => "A skill pick is not allowed.",
        LevelUpRefusal::NotEnoughSkillPoints => "The skill picks cost more than the points.",
        LevelUpRefusal::BadFeat => "A feat pick is not allowed.",
        LevelUpRefusal::BadPower => "A power pick is not allowed.",
        LevelUpRefusal::BadAbility => "The ability point cannot be spent that way.",
        _ => "The level was refused.",
    }
}

/// What a screen shows for a table row: its resolved name, else its label,
/// else `row N`. The core resolves the name at the query; the label is the
/// table's own resource label.
#[must_use]
pub fn row_display(row: &RowText) -> String {
    match (row.name.as_deref(), row.label.as_str()) {
        (Some(name), _) if !name.is_empty() => name.to_owned(),
        (_, label) if !label.is_empty() => label.to_owned(),
        _ => format!("row {}", row.row),
    }
}

/// Builds the picks of a `LevelUp` from the flat arrays GDScript sends.
///
/// * `class`: a `classes.2da` row, or a negative number for the policy's class.
/// * `skills` and `abilities`: flat pairs (row or ability, then the ranks or
///   points), so the length is even and no number is negative.
/// * An ability above 255 cannot be numbered; it is `None` here, and the core
///   refuses any ability above 5 as `BadAbility`.
///
/// `None` when an array is malformed; the caller sends nothing then.
#[must_use]
pub fn level_up_choices(
    class: i64,
    skills: &[i32],
    feats: &[i32],
    powers: &[i32],
    abilities: &[i32],
    fill_automatic: bool,
) -> Option<LevelUpChoices> {
    let class = if class < 0 {
        None
    } else {
        Some(i32::try_from(class).ok()?)
    };
    let (skill_pairs, skill_rest) = skills.as_chunks::<2>();
    let (ability_pairs, ability_rest) = abilities.as_chunks::<2>();
    if !skill_rest.is_empty() || !ability_rest.is_empty() {
        return None;
    }
    let mut picked_skills = Vec::new();
    for pair in skill_pairs {
        picked_skills.push((pair[0], u32::try_from(pair[1]).ok()?));
    }
    let mut picked_abilities = Vec::new();
    for pair in ability_pairs {
        picked_abilities.push((u8::try_from(pair[0]).ok()?, u32::try_from(pair[1]).ok()?));
    }
    Some(LevelUpChoices {
        class,
        skills: picked_skills,
        feats: feats.to_vec(),
        powers: powers.to_vec(),
        fill_automatic,
        abilities: picked_abilities,
    })
}

impl Stepper {
    /// The party in join order, leader included, with each member's pending
    /// level (from [`Query::CharacterStatus`]). Empty without a party.
    #[must_use]
    pub fn party_members(&self) -> Vec<PartyMember> {
        let control = &self.current.control;
        let player = self.player_id();
        control
            .party
            .iter()
            .map(|actor| {
                let status = self.character_status(*actor);
                let index = self.index_of(*actor);
                PartyMember {
                    actor: *actor,
                    index,
                    tag: index
                        .and_then(|i| self.entity_descriptor(i))
                        .and_then(|d| d.tag.clone()),
                    leader: control.leader == Some(*actor),
                    player: player == Some(*actor),
                    alive: status.as_ref().is_none_or(|s| s.alive),
                    pending_level: status.and_then(|s| s.pending_level),
                }
            })
            .collect()
    }

    /// Where the party has stood in this area (ADR-0048).
    #[must_use]
    pub fn explored_ground(&self) -> &std::collections::BTreeSet<(i32, i32)> {
        self.world.explored_ground()
    }

    /// What `RevealMap` revealed of this area.
    #[must_use]
    pub fn revealed_map(&self) -> cotoroid_protocol::MapView {
        self.world.presentation_view().map
    }

    /// What `SetMapPinEnabled` said, by waypoint tag.
    #[must_use]
    pub fn map_pin_overrides(&self) -> std::collections::BTreeMap<String, bool> {
        self.world.map_pin_overrides()
    }

    /// The party on the map: frontend index, leader, position in metres and
    /// the direction it looks, in radians from +X. A member with no entity in the snapshot is left out.
    #[must_use]
    pub fn map_party(&self) -> Vec<(usize, bool, f32, f32, f32)> {
        let leader = self.current.control.leader;
        self.current
            .control
            .party
            .iter()
            .filter_map(|actor| {
                let index = self.index_of(*actor)?;
                let view = self.current.entities.iter().find(|e| e.id == *actor)?;
                #[allow(clippy::cast_precision_loss)]
                Some((
                    index,
                    leader == Some(*actor),
                    view.position.x_mm as f32 / 1000.0,
                    view.position.y_mm as f32 / 1000.0,
                    // Facing 0 looks along +Y.
                    f32::from(
                        view.facing
                            .0
                            .wrapping_add(cotoroid_protocol::Facing::QUARTER_TURN),
                    ) / 65536.0
                        * std::f32::consts::TAU,
                ))
            })
            .collect()
    }

    /// The dark look entity `index` shows
    /// ([`cotoroid_core::alignment::dark_stage`]): 0 for its usual one and for
    /// an entity with no creature sheet.
    #[must_use]
    pub fn dark_stage(&self, index: usize) -> u8 {
        self.entity_id(index)
            .and_then(|id| self.world.sheet(id))
            .map_or(0, |s| cotoroid_core::alignment::dark_stage(s.good_evil))
    }

    /// The alignment of the companion in party-table slot `npc`
    /// ([`cotoroid_core::World::companion_alignment`]).
    #[must_use]
    pub fn companion_alignment(&self, npc: i32) -> Option<i32> {
        self.world.companion_alignment(npc)
    }

    /// The same for the companion made from `template` (a resref).
    #[must_use]
    pub fn template_alignment(&self, template: &str) -> Option<i32> {
        self.world.companion_alignment(self.template_npc(template)?)
    }

    /// The first name of the companion in party-table slot `npc`
    /// ([`cotoroid_core::World::companion_first_name`]).
    #[must_use]
    pub fn companion_first_name(&self, npc: i32) -> Option<String> {
        self.world.companion_first_name(npc)
    }

    /// The appearance row and body armour of the companion in party-table
    /// slot `npc` ([`cotoroid_core::World::companion_body`]).
    #[must_use]
    pub fn companion_body(&self, npc: i32) -> Option<(i32, Option<(i32, u8)>)> {
        self.world.companion_body(npc)
    }

    /// How the companion in party-table slot `npc` looks, wherever they are: [`Stepper::companion_body`] as models. `heads` are
    /// those of [`crate::creation::heads`].
    #[must_use]
    pub fn companion_figure(
        &self,
        npc: i32,
        heads: &[Option<String>],
    ) -> Option<crate::creation::PreviewBody> {
        let (appearance, armour) = self.companion_body(npc)?;
        let good_evil = self
            .companion_alignment(npc)
            .unwrap_or(cotoroid_core::creature::NEUTRAL_GOOD_EVIL);
        let rules = self.world.rules()?;
        let body = crate::creation::template_body(rules, heads, appearance, armour, good_evil);
        body.ok.then_some(body)
    }

    /// The party-table slot made from `template` (a resref).
    #[must_use]
    pub fn template_npc(&self, template: &str) -> Option<i32> {
        let party = self.world.party();
        (0..=cotoroid_core::party::MAX_NPC_ID).find(|npc| {
            party.slot(*npc).is_some_and(|s| {
                s.template
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(template))
            })
        })
    }

    /// The appearance row of entity `index`, `None` without a creature sheet.
    #[must_use]
    pub fn sheet_appearance(&self, index: usize) -> Option<i32> {
        Some(self.world.sheet(self.entity_id(index)?)?.appearance)
    }

    /// What says which portrait entity `index` has: the template of its party
    /// table slot, its appearance row, and whether it is the player. `None`
    /// for an entity with no creature sheet.
    #[must_use]
    pub fn portrait_source(&self, index: usize) -> Option<(Option<String>, i32, bool)> {
        let id = self.entity_id(index)?;
        let appearance = self.world.sheet(id)?.appearance;
        let party = self.world.party();
        let template = party
            .table_npc(id)
            .and_then(|npc| party.slot(npc))
            .and_then(|slot| slot.template.clone());
        Some((template, appearance, self.player_id() == Some(id)))
    }

    /// The core's status of `actor` (`None` for a missing entity or one with
    /// no creature sheet).
    #[must_use]
    pub fn character_status(&self, actor: EntityId) -> Option<CharacterStatusView> {
        self.world
            .query(&[Query::CharacterStatus { actor }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::CharacterStatus(v) => v,
                _ => None,
            })
    }

    /// What `actor`'s pending level may take, from [`Query::LevelUpOptions`].
    ///
    /// # Errors
    ///
    /// The refusal `LevelUp` would give before any pick (no sheet, dead, no
    /// pending level, at the cap, ...).
    pub fn level_up_options(&self, actor: EntityId) -> Result<LevelUpOptionsView, LevelUpRefusal> {
        self.world
            .query(&[Query::LevelUpOptions { actor }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::LevelUpOptions(v) => Some(v),
                _ => None,
            })
            .unwrap_or(Err(LevelUpRefusal::NotACreature))
    }

    /// The derived sheet of `actor`, from [`Query::CharacterSheet`].
    #[must_use]
    pub fn character_sheet(&self, actor: EntityId) -> Option<CharacterSheetView> {
        self.world
            .query(&[Query::CharacterSheet { actor }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::CharacterSheet(v) => v,
                _ => None,
            })
    }

    /// The journal with its texts, from [`Query::JournalText`], in the order
    /// of [`Query::Journal`].
    #[must_use]
    pub fn journal_text(&self) -> Vec<JournalTextView> {
        self.world
            .query(&[Query::JournalText])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::JournalText(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default()
    }

    // ---- help for the level-up choices: descriptions from the tables ----

    /// The talk table's text for an optional `strref` cell; `None` when the
    /// cell is empty, negative or the table has no (or a blank) text.
    pub(super) fn help_text(&self, strref: Option<i32>) -> Option<String> {
        self.talk_text(u32::try_from(strref?).ok()?)
    }

    /// The description of feat `row` (`feats.2da` `description`); `None` when
    /// it has none.
    #[must_use]
    pub fn feat_description(&self, row: i32) -> Option<String> {
        let feat = cotoroid_rules::FeatId(u32::try_from(row).ok()?);
        self.help_text(self.world.rules()?.feats.get(feat)?.description_strref)
    }

    /// The description of skill `row` (`skills.2da` `description`).
    #[must_use]
    pub fn skill_description(&self, row: i32) -> Option<String> {
        let skill = cotoroid_rules::SkillId(u32::try_from(row).ok()?);
        self.help_text(self.world.rules()?.skills.get(skill)?.description_strref)
    }

    /// The description of class `row` (`classes.2da` `description`).
    #[must_use]
    pub fn class_description(&self, row: i32) -> Option<String> {
        let class = cotoroid_rules::ClassId(u32::try_from(row).ok()?);
        self.help_text(self.world.rules()?.classes.get(class)?.description_strref)
    }

    /// The description of power `spell` (`spells.2da` `spelldesc`, a column
    /// the rules crate keeps in `extra`).
    #[must_use]
    pub fn power_description(&self, spell: i32) -> Option<String> {
        let row = cotoroid_rules::SpellId(u32::try_from(spell).ok()?);
        let cell = self
            .world
            .rules()?
            .spells
            .get(row)?
            .extra
            .get("spelldesc")?
            .as_deref()?;
        self.help_text(cell.trim().parse::<i32>().ok())
    }

    /// What a screen shows for power `spell`: the talk table's text for its
    /// `spells.2da` `name` (a column the rules crate keeps in `extra`), else
    /// the row's label; `None` when the table has no such row.
    #[must_use]
    pub fn power_name(&self, spell: i32) -> Option<String> {
        let row = cotoroid_rules::SpellId(u32::try_from(spell).ok()?);
        let row = self.world.rules()?.spells.get(row)?;
        let name = row
            .extra
            .get("name")
            .and_then(|c| c.as_deref())
            .and_then(|c| self.help_text(c.trim().parse::<i32>().ok()));
        name.or_else(|| row.label.clone())
    }

    /// The Force point cost of power `spell` (`spells.2da` `forcepoints`).
    #[must_use]
    pub fn power_cost(&self, spell: i32) -> Option<i32> {
        let row = cotoroid_rules::SpellId(u32::try_from(spell).ok()?);
        self.world.rules()?.spells.get(row)?.force_points
    }

    /// The key ability of skill `row`, 0 to 5 in the core's ability order
    /// (Str, Dex, Con, Int, Wis, Cha); `None` when the table names none.
    #[must_use]
    pub fn skill_key_ability(&self, row: i32) -> Option<i32> {
        use cotoroid_rules::Ability;
        let skill = cotoroid_rules::SkillId(u32::try_from(row).ok()?);
        Some(match self.world.rules()?.skills.get(skill)?.key_ability? {
            Ability::Str => 0,
            Ability::Dex => 1,
            Ability::Con => 2,
            Ability::Int => 3,
            Ability::Wis => 4,
            Ability::Cha => 5,
        })
    }

    /// The name of feat `row` for a relation line: the talk table's name, else
    /// the table's label.
    pub(super) fn feat_name_of(&self, id: cotoroid_rules::FeatId) -> Option<String> {
        let r = self.world.rules()?.feats.get(id)?;
        self.help_text(r.name_strref).or_else(|| r.label.clone())
    }

    /// The same by its row.
    #[must_use]
    pub fn feat_name(&self, row: i32) -> Option<String> {
        self.feat_name_of(cotoroid_rules::FeatId(u32::try_from(row).ok()?))
    }

    /// Every feat that class `class` can choose at some level, with what each needs, and the `known` ones
    /// ([`crate::growth::feats`]).
    #[must_use]
    pub fn feat_growth(&self, class: i32, known: &[i32]) -> Vec<crate::growth::Growth> {
        let rules = self.world.rules();
        rules.map_or_else(Vec::new, |rules| crate::growth::feats(rules, class, known))
    }

    /// The same for the Force powers that `actor` can learn ([`crate::growth::powers`]).
    #[must_use]
    pub fn power_growth(
        &self,
        actor: EntityId,
        class: i32,
        known: &[i32],
    ) -> Vec<crate::growth::Growth> {
        let is_player = self.player_id() == Some(actor);
        let rules = self.world.rules();
        rules.map_or_else(Vec::new, |rules| {
            crate::growth::powers(rules, class, known, is_player)
        })
    }

    /// The feats feat `row` requires (`prereqfeat1`, `prereqfeat2`), by name.
    #[must_use]
    pub fn feat_requires(&self, row: i32) -> Vec<String> {
        let Some(rules) = u32::try_from(row)
            .ok()
            .and_then(|r| self.world.rules()?.feats.get(cotoroid_rules::FeatId(r)))
        else {
            return Vec::new();
        };
        [rules.prereq_feat1, rules.prereq_feat2]
            .into_iter()
            .flatten()
            .filter_map(|f| self.feat_name_of(f))
            .collect()
    }

    /// The feat that follows feat `row` in its chain (`successor`), by name.
    #[must_use]
    pub fn feat_successor(&self, row: i32) -> Option<String> {
        let feat = cotoroid_rules::FeatId(u32::try_from(row).ok()?);
        let next = self.world.rules()?.feats.get(feat)?.successor?;
        self.feat_name_of(next)
    }

    /// Queues `LevelUp` for `actor` (the player or a party member) with
    /// `choices`. The core validates it; read the answer with
    /// [`Stepper::level_up_outcome`] once a batch has run (with the clock
    /// held, the next [`Stepper::advance`] applies it at the current tick).
    pub fn level_up(&mut self, actor: EntityId, choices: LevelUpChoices) -> CommandId {
        self.queue(CoreCommand::LevelUp { actor, choices })
    }

    /// The result of the `LevelUp` command `id`.
    #[must_use]
    pub fn level_up_outcome(&self, id: CommandId) -> LevelUpOutcome {
        match self.result(id) {
            None => LevelUpOutcome::Pending,
            Some((_, CommandOutcome::Accepted { .. })) => LevelUpOutcome::Taken,
            Some((_, CommandOutcome::Rejected(RejectReason::CannotLevelUp(r)))) => {
                LevelUpOutcome::Refused(r)
            }
            Some((_, CommandOutcome::Rejected(r))) => LevelUpOutcome::Rejected(r),
            Some((_, _)) => LevelUpOutcome::Superseded,
        }
    }

    /// The hash of the state a Cotoroid save would keep (the header's
    /// `snapshot_hash`), for comparing two runs that reach the same state by
    /// different roads. `None` when the core cannot encode it.
    #[must_use]
    pub fn saved_state_hash(&self) -> Option<String> {
        cotoroid_core::world_save::snapshot_hash(&self.world).ok()
    }

    /// **Test-only.** Gives the player `amount` experience at the start of
    /// core tick `tick`, as a script's `GiveXPToCreature` would (the CLI's
    /// `module run --force-xp TICK:AMOUNT`). `false` without a player.
    pub fn schedule_force_experience(&mut self, tick: u64, amount: i32) -> bool {
        let Some(player) = self.player_id() else {
            return false;
        };
        self.world.force_experience(tick, player, amount);
        self.affordance_cache.get_mut().take();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_built_from_flat_pairs() {
        let c = level_up_choices(2, &[3, 2, 4, 1], &[7], &[1, 2], &[5, 1], true).unwrap();
        assert_eq!(c.class, Some(2));
        assert_eq!(c.skills, vec![(3, 2), (4, 1)]);
        assert_eq!(c.feats, vec![7]);
        assert_eq!(c.powers, vec![1, 2]);
        assert_eq!(c.abilities, vec![(5, 1)]);
        assert!(c.fill_automatic);
        // A negative class is the policy's class.
        assert_eq!(
            level_up_choices(-1, &[], &[], &[], &[], false)
                .unwrap()
                .class,
            None
        );
    }

    #[test]
    fn malformed_arrays_send_nothing() {
        assert!(level_up_choices(0, &[1], &[], &[], &[], false).is_none());
        assert!(level_up_choices(0, &[], &[], &[], &[1, 2, 3], false).is_none());
        assert!(level_up_choices(0, &[1, -2], &[], &[], &[], false).is_none());
        assert!(level_up_choices(0, &[], &[], &[], &[300, 1], false).is_none());
        assert!(level_up_choices(0, &[], &[], &[], &[1, -1], false).is_none());
        assert!(level_up_choices(i64::MAX, &[], &[], &[], &[], false).is_none());
    }

    #[test]
    fn a_row_shows_its_name_then_its_label_then_its_number() {
        let mut row = RowText {
            row: 4,
            label: "lbl".into(),
            name_ref: Some(1),
            name: Some("shown".into()),
        };
        assert_eq!(row_display(&row), "shown");
        row.name = None;
        assert_eq!(row_display(&row), "lbl");
        row.label.clear();
        assert_eq!(row_display(&row), "row 4");
    }

    #[test]
    fn outcomes_name_their_state_and_reason() {
        assert_eq!(LevelUpOutcome::Pending.state(), "pending");
        assert_eq!(LevelUpOutcome::Taken.state(), "accepted");
        let refused = LevelUpOutcome::Refused(LevelUpRefusal::BadAbility);
        assert_eq!(refused.state(), "refused");
        assert_eq!(refused.reason(), "bad_ability");
        assert!(refused.sentence().contains("bad_ability"));
        assert_eq!(LevelUpOutcome::Taken.sentence(), "");
        let rejected = LevelUpOutcome::Rejected(RejectReason::NotInParty);
        assert_eq!(rejected.reason(), "not_in_party");
    }
}
