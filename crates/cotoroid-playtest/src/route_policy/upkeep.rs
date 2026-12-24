// SPDX-License-Identifier: GPL-3.0-or-later

//! Out-of-combat upkeep: level-ups, equipment and armour.

use super::*;

/// Ticks between two looks at a held level's options: the class step comes from
/// a script, and no event names it.
const HOLD_RECHECK_TICKS: u64 = 300;

/// The Force class the content has given the player, if it has: one held, or
/// the only class the level may go in (after the content's class change the
/// options list that class alone). Before that a Force class can be on the list
/// as one a character could add, and that is not the content's step: taking it
/// there would skip the training that gives it.
#[must_use]
pub fn granted_force_class(view: &LevelUpOptionsView) -> Option<i32> {
    view.classes
        .iter()
        .find(|c| c.force_points > 0 && (c.held_levels > 0 || view.classes.len() == 1))
        .map(|c| c.class.row)
}

/// What the build plan does with a pending level: `None` holds it. Otherwise the
/// choices name the class and the wanted feats it offers, with the rest
/// automatic.
#[must_use]
pub fn planned_level(plan: &BuildPlan, view: &LevelUpOptionsView) -> Option<LevelUpChoices> {
    let granted = granted_force_class(view);
    if granted.is_none()
        && plan
            .hold_jedi_from
            .is_some_and(|from| view.new_level >= from)
    {
        return None;
    }
    // With no class named, a level goes in the last class held.
    let class = granted
        .and_then(|row| view.classes.iter().find(|c| c.class.row == row))
        .or_else(|| view.classes.iter().rfind(|c| c.held_levels > 0))
        .or_else(|| view.classes.first())?;
    let open = usize::try_from(class.feat_picks.iter().sum::<i32>().max(0)).unwrap_or(0);
    let feats = plan
        .picks
        .iter()
        .filter_map(|label| {
            class
                .feats
                .iter()
                .find(|f| (f.regular || f.bonus) && f.feat.label.eq_ignore_ascii_case(label))
        })
        .map(|f| f.feat.row)
        .take(open)
        .collect();
    // (route-v41) A pick that names a Force power the level offers takes a
    // power pick (Cure for a Consular, who heals between fights without
    // items: the automatic ranking took a buff).
    let power_open = usize::try_from(class.power_picks.max(0)).unwrap_or(0);
    let powers = plan
        .picks
        .iter()
        .filter_map(|label| {
            class
                .powers
                .iter()
                .find(|p| p.label.eq_ignore_ascii_case(label))
        })
        .map(|p| p.row)
        .take(power_open)
        .collect();
    Some(LevelUpChoices {
        class: Some(class.class.row),
        feats,
        powers,
        fill_automatic: true,
        ..LevelUpChoices::default()
    })
}

impl RoutePolicy {
    /// The answer to a level-up options query arrives alone: spend the level
    /// as the build plan says, or hold it and look again later.
    pub(super) fn rule_level_options_answer(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        let actor = self.level_options_actor?;
        let answer = obs.query_results.iter().find_map(|r| match r {
            QueryResult::LevelUpOptions(answer) => Some(answer),
            _ => None,
        })?;
        self.level_options_actor = None;
        let choices = answer.as_ref().ok().map(|v| planned_level(&self.build, v));
        Some(match choices {
            Some(Some(choices)) => {
                *self.level_up_attempts.entry(actor).or_default() += 1;
                Self::level_up_decision(actor, &choices)
            }
            Some(None) => {
                self.level_hold_until = obs.snapshot.tick.0 + HOLD_RECHECK_TICKS;
                Decision {
                    reasons: vec![DecisionReason {
                        code: "hold_level".to_string(),
                        explanation: "holding the level for a Force class".to_string(),
                    }],
                    ..Decision::default()
                }
            }
            None => {
                *self.level_up_attempts.entry(actor).or_default() += 1;
                Decision::default()
            }
        })
    }

    pub(super) fn level_up_decision(actor: EntityId, choices: &LevelUpChoices) -> Decision {
        Decision {
            queries: Vec::new(),
            commands: vec![CoreCommand::LevelUp {
                actor,
                choices: choices.clone(),
            }],
            reasons: vec![DecisionReason {
                code: "level_up".to_string(),
                explanation: format!("applying pending level to actor {actor:?}"),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: Some(GoalInfo {
                kind: "levelup".to_string(),
                target_node: None,
                entity_id: Some(actor),
                summary: format!("level up {actor:?}"),
            }),
        }
    }

    pub(super) fn rule_level_ups(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let member_statuses = &f.member_statuses;
        // Priority 7: Pending level-ups (out of combat)
        for &actor in &obs.snapshot.control.party {
            if let Some(status) = member_statuses.get(&actor)
                && status.pending_level.unwrap_or(0) > 0
            {
                if self.level_up_attempts.get(&actor).copied().unwrap_or(0) >= MAX_LEVEL_UP_ATTEMPTS
                {
                    continue;
                }
                if actor == obs.module.player && !self.build.is_auto() {
                    if obs.snapshot.tick.0 < self.level_hold_until {
                        continue;
                    }
                    self.level_options_actor = Some(actor);
                    return Some(Decision {
                        queries: vec![Query::LevelUpOptions { actor }],
                        reasons: vec![DecisionReason {
                            code: "query_level_options".to_string(),
                            explanation: "reading what the pending level offers".to_string(),
                        }],
                        ..Decision::default()
                    });
                }
                self.level_query_actor = Some(actor);
                return Some(Decision {
                    queries: vec![Query::DefaultLevelUpChoices { actor }],
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "query_level_up".to_string(),
                        explanation: format!("requesting default choices for {:?}", actor),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: None,
                });
            }
        }
        None
    }

    /// The living party members whose worn gear is known, the leader first,
    /// then the others in party order, each with what is worn by slot
    /// (route-v26; before, only the leader was dressed).
    pub(super) fn gear_members(f: &Frame<'_>) -> Vec<(EntityId, BTreeMap<u8, String>)> {
        let mut out = Vec::new();
        let others = f
            .obs
            .snapshot
            .control
            .party
            .iter()
            .copied()
            .filter(|m| *m != f.leader);
        for member in std::iter::once(f.leader).chain(others) {
            if f.member_statuses.get(&member).is_some_and(|s| !s.alive) {
                continue;
            }
            let worn = if member == f.leader {
                f.leader_equipped_tags.clone()
            } else if let Some(w) = f.member_equipped.get(&member) {
                w.clone()
            } else {
                continue;
            };
            out.push((member, worn));
        }
        out
    }

    /// Whether `actor` may put `item` in `slot`, as far as the options read
    /// for that actor say (an unread item is given the benefit of the doubt).
    pub(super) fn may_wear(&self, actor: EntityId, item: ItemId, slot: u8) -> bool {
        self.gear_options
            .get(&(actor, item))
            .is_none_or(|o| o.equipment.iter().all(|e| e.slot != slot || e.legal))
    }

    /// Whether the pack item may be offered to `actor` for `slot`: it fits the
    /// slot, is not banned for the goal, and is not one a script of the
    /// module reads from the leader (route-v26).
    fn gear_fits(
        &self,
        f: &Frame<'_>,
        actor: EntityId,
        it: &ItemView,
        slot: u8,
        banned: &BTreeSet<String>,
    ) -> bool {
        (it.equip_slots & (1 << slot)) != 0
            && !banned.contains(&it.tag.to_ascii_lowercase())
            && (actor == f.leader
                || !self
                    .worn_tests
                    .iter()
                    .any(|(t, _)| t.eq_ignore_ascii_case(&it.tag)))
            && !(slot == SLOT_BODY && self.bars_powers(actor, it.base_item))
            && self.may_wear(actor, it.item, slot)
    }

    /// The decision to read the options of pack items for one member.
    fn gear_options_query(&mut self, actor: EntityId, items: Vec<ItemId>, code: &str) -> Decision {
        let queries = items
            .into_iter()
            .map(|item| {
                self.gear_pending.insert(item, actor);
                self.gear_asked.insert((actor, item));
                Query::ItemOptions { actor, item }
            })
            .collect();
        Decision {
            queries,
            commands: Vec::new(),
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: format!("reading the gear options for {actor:?}"),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: None,
        }
    }

    /// One equip order for a member.
    pub(super) fn equip_decision(
        actor: EntityId,
        item: ItemId,
        slot: u8,
        code: &str,
        explanation: String,
        summary: String,
    ) -> Decision {
        Decision {
            queries: Vec::new(),
            commands: vec![CoreCommand::Equip { actor, item, slot }],
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation: format!("{explanation} ({actor:?})"),
            }],
            candidates: Vec::new(),
            chosen_action: Some(ChosenAction {
                name: "equip".to_string(),
                target_node: None,
                entity_id: None,
                command: None,
            }),
            goal: Some(GoalInfo {
                kind: "equip".to_string(),
                target_node: None,
                entity_id: None,
                summary,
            }),
        }
    }

    pub(super) fn rule_equip_basics(&mut self, f: &Frame<'_>) -> Option<Decision> {
        // Priority 7b: equip unequipped weapons and armor (out of combat).
        // Route-v26: for every living party member, the leader first (the
        // pack is shared, the options are read per member). An equip is
        // tried a few times at most, so a refusal does not stall the rules.
        let banned = self.nowear_tags();
        for (actor, worn) in Self::gear_members(f) {
            for (slot, code, what) in [
                (SLOT_RIGHT_WEAPON, "equip_weapon", "weapon"),
                (SLOT_BODY, "equip_armor", "armor"),
            ] {
                if worn.contains_key(&slot)
                    || (slot == SLOT_RIGHT_WEAPON && self.main_hand_held(actor))
                {
                    continue;
                }
                let pick = f
                    .gear_pool
                    .iter()
                    .filter(|it| self.gear_fits(f, actor, it, slot, &banned))
                    .filter(|it| {
                        self.gear_attempts
                            .get(&(actor, it.item, slot))
                            .is_none_or(|n| *n < GEAR_EQUIP_TRIES)
                    })
                    .min_by_key(|it| it.item.0)
                    .map(|it| it.item);
                if let Some(item) = pick {
                    *self.gear_attempts.entry((actor, item, slot)).or_insert(0) += 1;
                    let explanation = match slot {
                        SLOT_RIGHT_WEAPON => {
                            format!("equipping weapon {item:?} in the right-hand weapon slot")
                        }
                        _ => format!("equipping armor {item:?} in the body slot"),
                    };
                    return Some(Self::equip_decision(
                        actor,
                        item,
                        slot,
                        code,
                        explanation,
                        format!("equip {what} {item:?}"),
                    ));
                }
            }
        }
        None
    }

    /// (route-v113) A leader who stands in a fight with empty hands takes the
    /// pack's best weapon. Weapons are sorted out between fights, but a script
    /// can put a character in charge with a fight already on: KotOR II's
    /// Handmaiden met Atris with her fists, and the pack full of swords.
    pub(super) fn rule_arm_in_fight(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader = f.leader;
        if fight.hostiles.is_empty()
            || f.leader_equipped_tags.is_empty()
            || f.leader_equipped_tags.contains_key(&SLOT_RIGHT_WEAPON)
            || self.main_hand_held(leader)
        {
            return None;
        }
        let banned = self.nowear_tags();
        let weapons: Vec<ItemId> = f
            .gear_pool
            .iter()
            .filter(|it| self.gear_fits(f, leader, it, SLOT_RIGHT_WEAPON, &banned))
            .map(|it| it.item)
            .filter(|i| {
                self.gear_attempts
                    .get(&(leader, *i, SLOT_RIGHT_WEAPON))
                    .is_none_or(|n| *n < GEAR_EQUIP_TRIES)
            })
            .collect();
        let unread: Vec<ItemId> = weapons
            .iter()
            .copied()
            .filter(|i| {
                !self.gear_options.contains_key(&(leader, *i))
                    && !self.gear_asked.contains(&(leader, *i))
            })
            .collect();
        if !unread.is_empty() {
            return Some(self.gear_options_query(leader, unread, "query_weapon_options"));
        }
        let rating = |i: &ItemId| {
            self.gear_options
                .get(&(leader, *i))?
                .equipment
                .iter()
                .filter(|e| e.slot == SLOT_RIGHT_WEAPON && e.legal)
                .filter_map(|e| e.comparison)
                .max()
        };
        let item = weapons
            .into_iter()
            .filter(|i| rating(i).is_some_and(|r| r > 0))
            .max_by_key(|i| (rating(i), std::cmp::Reverse(i.0)))?;
        *self
            .gear_attempts
            .entry((leader, item, SLOT_RIGHT_WEAPON))
            .or_insert(0) += 1;
        Some(Self::equip_decision(
            leader,
            item,
            SLOT_RIGHT_WEAPON,
            "equip_weapon_in_fight",
            format!("empty hands in a fight: taking {item:?}"),
            format!("wield {item:?}"),
        ))
    }

    /// (route-v145) A belt, gloves, a helmet or an implant that ranks above
    /// the one worn is put on instead. Each is tried once.
    pub(super) fn rule_equip_higher_rank(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let banned = self.nowear_tags();
        for (actor, worn) in Self::gear_members(f) {
            for slot in RANKED_SLOTS {
                let Some(held) = worn.get(&slot).and_then(|t| super::shop::gear_rank(t)) else {
                    continue;
                };
                let item = f
                    .gear_pool
                    .iter()
                    .filter(|it| {
                        self.gear_fits(f, actor, it, slot, &banned)
                            && !self.equip_tried.contains(&(actor, it.item, slot))
                    })
                    .filter_map(|it| Some((super::shop::gear_rank(&it.tag)?, it.item)))
                    .filter(|(rank, _)| *rank > held)
                    .max_by_key(|(rank, item)| (*rank, std::cmp::Reverse(item.0)))
                    .map(|(_, item)| item);
                if let Some(item) = item {
                    self.equip_tried.insert((actor, item, slot));
                    return Some(Self::equip_decision(
                        actor,
                        item,
                        slot,
                        "equip_higher_rank",
                        format!("wearing {item:?} in slot {slot}: it ranks above the one worn"),
                        format!("wear {item:?} in slot {slot}"),
                    ));
                }
            }
        }
        None
    }

    pub(super) fn rule_equip_empty_slots(&mut self, f: &Frame<'_>) -> Option<Decision> {
        // Priority 7c: wear whatever else fits an empty slot (implants,
        // belts, gloves, helmets, armbands). Each item is tried once per
        // member and slot, so a refused equip is not repeated (route-v26:
        // every living member, the leader first).
        let banned = self.nowear_tags();
        for (actor, worn) in Self::gear_members(f) {
            for slot in WEARABLE_SLOTS {
                if worn.contains_key(&slot) {
                    continue;
                }
                let item = f
                    .gear_pool
                    .iter()
                    .filter(|it| {
                        self.gear_fits(f, actor, it, slot, &banned)
                            && !self.equip_tried.contains(&(actor, it.item, slot))
                    })
                    .min_by_key(|it| it.item.0)
                    .map(|it| it.item);
                if let Some(item) = item {
                    self.equip_tried.insert((actor, item, slot));
                    return Some(Self::equip_decision(
                        actor,
                        item,
                        slot,
                        "equip_empty_slot",
                        format!("wearing {item:?} in the empty slot {slot}"),
                        format!("wear {item:?} in slot {slot}"),
                    ));
                }
            }
        }
        None
    }

    pub(super) fn rule_tough_foe_prep(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader = f.leader;
        let inventory_items = &f.inventory_items;
        let hostiles = &fight.hostiles;
        // Priority 7d: against a hostile with many hit points, swap the main-hand weapon for a pack weapon the game's own
        // comparison (attack bonus, then damage) rates higher; a ranged one
        // shoots the attackers as they come. Each pack weapon is compared
        // once; the comparison comes from `ItemOptions`.
        let tough_foe = hostiles.iter().any(|aff| {
            self.hostile_max_hp
                .get(&aff.target)
                .is_some_and(|hp| *hp >= TOUGH_FOE_HP)
        });

        // Priority 7e: before a fight with a tough foe, use a pack item
        // that works on oneself and is not a healing item (a stim): the
        // item's own power buffs the user. Each item once.
        if tough_foe {
            let mut unknown = Vec::new();
            for it in inventory_items.iter().filter(|it| it.usable) {
                if self.held_back(f, it) {
                    continue;
                }
                if self.buffs_used.contains(&it.item) {
                    continue;
                }
                let Some(opts) = self.cached_item_options.get(&it.item) else {
                    unknown.push(Query::ItemOptions {
                        actor: leader,
                        item: it.item,
                    });
                    continue;
                };
                if opts.use_category == ItemUseCategory::Other
                    && opts.legal_target_kinds.self_target
                {
                    self.buffs_used.insert(it.item);
                    return Some(Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::UseItem {
                            actor: leader,
                            item: it.item,
                            target: leader,
                            queue: QueueMode::Free,
                        }],
                        reasons: vec![DecisionReason {
                            code: "use_self_item".to_string(),
                            explanation: format!(
                                "using {:?} on oneself before a tough fight",
                                it.item
                            ),
                        }],
                        candidates: Vec::new(),
                        chosen_action: Some(ChosenAction {
                            name: "use_item".to_string(),
                            target_node: None,
                            entity_id: Some(leader),
                            command: None,
                        }),
                        goal: Some(GoalInfo {
                            kind: "buff".to_string(),
                            target_node: None,
                            entity_id: Some(leader),
                            summary: format!("use {:?} before the fight", it.item),
                        }),
                    });
                }
            }
            if !unknown.is_empty() {
                return Some(Decision {
                    queries: unknown,
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "query_buff_options".to_string(),
                        explanation: "inspecting usable pack items".to_string(),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: None,
                });
            }
        }
        // Every comparison is made against the weapon in hand when the
        // options were read, so two pack weapons that both rate above it
        // cannot be told apart by equipping them one after the other (the
        // last one would win, whatever it is). All unchecked pack weapons
        // are read first; then the one the game rates highest is wielded.
        // Route-v26: the same for every living member, the leader first; the
        // options and the comparison are the member's own.
        for (actor, worn) in Self::gear_members(f) {
            if !worn.contains_key(&SLOT_RIGHT_WEAPON) || self.main_hand_held(actor) {
                continue;
            }
            // (route-v45) Comparisons read against another weapon are stale.
            let held = worn.get(&SLOT_RIGHT_WEAPON).cloned();
            if let Some(before) = self.weapon_basis.insert(actor, held.clone())
                && before != held
            {
                self.weapon_checked.retain(|(a, _)| *a != actor);
                let weapons: BTreeSet<ItemId> = f
                    .gear_pool
                    .iter()
                    .filter(|it| (it.equip_slots & (1 << SLOT_RIGHT_WEAPON)) != 0)
                    .map(|it| it.item)
                    .collect();
                self.gear_options
                    .retain(|(a, i), _| *a != actor || !weapons.contains(i));
                self.gear_asked
                    .retain(|(a, i)| *a != actor || !weapons.contains(i));
            }
            let mut unknown = Vec::new();
            let mut best: Option<(ItemId, i64)> = None;
            let mut considered = Vec::new();
            for it in f
                .gear_pool
                .iter()
                .filter(|it| (it.equip_slots & (1 << SLOT_RIGHT_WEAPON)) != 0)
            {
                if self.weapon_checked.contains(&(actor, it.item))
                    || (!it.tag.is_empty()
                        && self
                            .weapon_left
                            .contains(&(actor, it.tag.to_ascii_lowercase())))
                {
                    continue;
                }
                let Some(opts) = self.gear_options.get(&(actor, it.item)) else {
                    if self.gear_asked.contains(&(actor, it.item)) {
                        considered.push(it.item);
                    } else {
                        unknown.push(it.item);
                    }
                    continue;
                };
                let rating = opts
                    .equipment
                    .iter()
                    .filter(|e| e.slot == SLOT_RIGHT_WEAPON && e.legal)
                    .filter_map(|e| e.comparison)
                    .filter(|c| *c > 0)
                    .max();
                // (route-v45) A better weapon is taken whenever the party is out
                // of combat; before, only with a tough foe in sight, and the
                // first weapon found stayed in hand the rest of the time.
                considered.push(it.item);
                if let Some(r) = rating
                    && best.is_none_or(|(_, b)| i64::from(r) > b)
                {
                    best = Some((it.item, i64::from(r)));
                }
            }
            if !unknown.is_empty() {
                return Some(self.gear_options_query(actor, unknown, "query_weapon_options"));
            }
            self.weapon_checked
                .extend(considered.into_iter().map(|i| (actor, i)));
            if let Some((item, _)) = best {
                // (route-v190) The weapon put down is not taken back in this
                // module, so a comparison that rates each of two weapons
                // above the other cannot start a swap loop.
                if let Some(tag) = held.filter(|t| !t.is_empty()) {
                    self.weapon_left.insert((actor, tag));
                }
                return Some(Self::equip_decision(
                    actor,
                    item,
                    SLOT_RIGHT_WEAPON,
                    "equip_better_weapon",
                    format!("the comparison rates {item:?} highest above the weapon in hand"),
                    format!("wield {item:?}"),
                ));
            }
        }
        None
    }

    pub(super) fn rule_wear_tested_items(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader = f.leader;
        let inventory_items = &f.inventory_items;
        let leader_equipped_tags = &f.leader_equipped_tags;
        let in_combat = fight.in_combat;
        // Priority 7e2 (policy v12): wear an item a script of this module
        // reads from an equipment slot. The plot graph lists them (a gate
        // that looks at what the party wears); the pack is searched by tag.
        // Each item is tried once per slot and module, and what is worn in a
        // tested slot is not swapped out by the armour comparison below.
        let banned = self.nowear_tags();
        if !in_combat {
            for (tag, slot) in &self.worn_tests {
                if leader_equipped_tags.get(slot) == Some(tag) {
                    continue;
                }
                if banned.contains(tag) {
                    continue;
                }
                let item = inventory_items
                    .iter()
                    .filter(|it| {
                        it.tag.eq_ignore_ascii_case(tag)
                            && (it.equip_slots & (1 << *slot)) != 0
                            && !self.wear_tried.contains(&(it.item, *slot))
                    })
                    .min_by_key(|it| it.item.0);
                if let Some(it) = item {
                    let (item, slot) = (it.item, *slot);
                    self.wear_tried.insert((item, slot));
                    return Some(Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::Equip {
                            actor: leader,
                            item,
                            slot,
                        }],
                        reasons: vec![DecisionReason {
                            code: "wear_tested_item".to_string(),
                            explanation: format!(
                                "a script of this module reads slot {slot}; wearing {item:?}"
                            ),
                        }],
                        candidates: Vec::new(),
                        chosen_action: Some(ChosenAction {
                            name: "equip".to_string(),
                            target_node: None,
                            entity_id: None,
                            command: None,
                        }),
                        goal: Some(GoalInfo {
                            kind: "equip".to_string(),
                            target_node: None,
                            entity_id: None,
                            summary: format!("wear {item:?} in slot {slot}"),
                        }),
                    });
                }
            }
            // (route-v41) `@wield:TAG`: the plan's weapon in the main hand.
            let wield = self.wield_tag();
            if let Some(tag) = wield
                && !self.main_hand_held(leader)
                && !leader_equipped_tags
                    .get(&SLOT_RIGHT_WEAPON)
                    .is_some_and(|w| crate::goals::tag_matches(&tag, w))
                && let Some(it) = inventory_items
                    .iter()
                    .filter(|it| {
                        crate::goals::tag_matches(&tag, &it.tag)
                            && (it.equip_slots & (1 << SLOT_RIGHT_WEAPON)) != 0
                            && !self.wear_tried.contains(&(it.item, SLOT_RIGHT_WEAPON))
                    })
                    .min_by_key(|it| it.item.0)
            {
                let item = it.item;
                self.wear_tried.insert((item, SLOT_RIGHT_WEAPON));
                return Some(Self::equip_decision(
                    leader,
                    item,
                    SLOT_RIGHT_WEAPON,
                    "wield_plan_weapon",
                    format!("the plan wields {tag} ({item:?})"),
                    format!("wield {item:?}"),
                ));
            }
        }
        None
    }

    /// (route-v182) The body gear was changed just now, and whether it bars the
    /// wearer's powers is not read yet.
    pub(super) fn body_settles(&self, now: u64) -> bool {
        self.body_changed_at
            .is_some_and(|at| now <= at + BODY_SETTLES_TICKS)
    }

    pub(super) fn rule_better_armor(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let in_combat = fight.in_combat;
        let banned = self.nowear_tags();

        // Priority 7f: better body armour (policy v9). Every pack armour is
        // read once, and the one the game's comparison rates highest above
        // the armour worn is put on, if the equip rules allow it (an armour
        // the member may not wear shows as illegal and is skipped). Route-v26:
        // for every living member, the leader first, with the member's own
        // options (legality and comparison differ from one wearer to the
        // next).
        if in_combat {
            return None;
        }
        // (route-v182) Nothing else is begun until the powers were read in the new
        // gear. On KotOR II's Malachor the leader went through a door two ticks
        // after the change, and fought its hardest fight with its Speed, Valour
        // and Enlightenment barred: body gear cannot be changed in a fight.
        let settles = self.body_settles(f.obs.snapshot.tick.0)
            && !self
                .leader_body
                .is_some_and(|body| self.bars_powers(f.leader, body));
        if settles {
            return Some(Self::hold(
                "armor_settles",
                "equip",
                "reading what the new armour does to the powers",
            ));
        }
        for (actor, worn) in Self::gear_members(f) {
            let body_is_tested = actor == f.leader
                && worn.get(&SLOT_BODY).is_some_and(|w| {
                    self.worn_tests
                        .iter()
                        .any(|(t, s)| *s == SLOT_BODY && t == w)
                });
            if !worn.contains_key(&SLOT_BODY) || body_is_tested {
                continue;
            }
            // (route-v150) Gear that bars the wearer's powers goes for any
            // that does not.
            let barred = actor == f.leader
                && self
                    .leader_body
                    .is_some_and(|body| self.bars_powers(actor, body));
            let mut unknown = Vec::new();
            let mut best: Option<(ItemId, i32)> = None;
            let mut considered = Vec::new();
            for it in f
                .gear_pool
                .iter()
                .filter(|it| (it.equip_slots & (1 << SLOT_BODY)) != 0)
                .filter(|it| !banned.contains(&it.tag.to_ascii_lowercase()))
                .filter(|it| {
                    actor == f.leader
                        || !self
                            .worn_tests
                            .iter()
                            .any(|(t, _)| t.eq_ignore_ascii_case(&it.tag))
                })
                .filter(|it| !self.bars_powers(actor, it.base_item))
                .filter(|it| !self.armor_checked.contains(&(actor, it.item)))
            {
                let Some(opts) = self.gear_options.get(&(actor, it.item)) else {
                    if self.gear_asked.contains(&(actor, it.item)) {
                        considered.push(it.item);
                    } else {
                        unknown.push(it.item);
                    }
                    continue;
                };
                considered.push(it.item);
                let rating = opts
                    .equipment
                    .iter()
                    .filter(|e| e.slot == SLOT_BODY && e.legal)
                    .filter_map(|e| e.comparison)
                    .filter(|c| *c > 0 || barred)
                    .max();
                if let Some(r) = rating
                    && best.is_none_or(|(_, b)| r > b)
                {
                    best = Some((it.item, r));
                }
            }
            if !unknown.is_empty() {
                return Some(self.gear_options_query(actor, unknown, "query_armor_options"));
            }
            self.armor_checked
                .extend(considered.into_iter().map(|i| (actor, i)));
            if let Some((item, _)) = best {
                if actor == f.leader && self.powers.knows_powers(actor) {
                    self.body_changed_at = Some(f.obs.snapshot.tick.0);
                }
                return Some(Self::equip_decision(
                    actor,
                    item,
                    SLOT_BODY,
                    "equip_better_armor",
                    format!("the comparison rates {item:?} above the armour worn"),
                    format!("wear {item:?}"),
                ));
            }
        }
        None
    }
}
