// SPDX-License-Identifier: GPL-3.0-or-later

//! Store windows: buying healing and selling surplus.

use super::*;

/// (route-v145) The rank of an item the game's comparison says nothing of,
/// from its name: KotOR II numbers its helmets, gloves, belts and implants by
/// their worth (`a_belt_01` to `a_belt_30`, `e_imp1_01` to `e_imp4_10`).
/// `None` for any other name.
pub(super) fn gear_rank(tag: &str) -> Option<u32> {
    let tag = tag.to_ascii_lowercase();
    let (series, number) = tag.rsplit_once('_')?;
    let number: u32 = number.parse().ok()?;
    let grade = match series {
        "a_helmet" | "a_gloves" | "a_belt" => 0,
        _ => series.strip_prefix("e_imp")?.parse().ok()?,
    };
    Some(number * 10 + grade)
}

/// (route-v158) The `baseitems.2da` rows of things no slot takes that are only
/// worth their price: glow rods, collar lights, torches, trinkets and pazaak
/// cards. Everything else no slot takes is kept (spikes, parts, mines,
/// crystals, upgrades, plot items): the owner's rule is that what is bought
/// back later costs far more than it fetched.
const JUNK_BASES: [i32; 5] = [61, 62, 63, 65, 86];

/// (route-v158) Lightsabers, double and short ones too, are never sold.
const SABER_BASES: [i32; 3] = [8, 9, 10];

/// (route-v158) How many of one kind of armour, belt, implant or droid part
/// that nobody present is better off with are kept for the others.
const SPARES_KEPT: u32 = 2;

/// (route-v192) How many guns, and how many melee weapons, that nobody present
/// is better off with are kept for the companions who are away.
const WEAPONS_KEPT: usize = 2;

/// (route-v192) The base items that shoot: pistols, rifles, heavy weapons.
const GUN_BASES: std::ops::RangeInclusive<i32> = 12..=24;
/// The guns with rows elsewhere: the blaster rifle, KotOR II's mining lasers.
const OTHER_GUN_BASES: [i32; 3] = [77, 104, 105];

/// (route-v158) What an empty upgrade slot may add to a weapon, in the unit of
/// the game's comparison (twentieths of a hit point a round): about two points
/// a blow that mostly lands. A guess.
const UPGRADE_SLOT_WORTH: i32 = 30;

impl RoutePolicy {
    /// (route-v158) How many of the pack stack `it`, gear that nobody present
    /// is better off with, may be sold. A weapon: all of it. Anything else:
    /// what the pack holds of it above [`SPARES_KEPT`], the stack with the
    /// highest number first.
    fn surplus(&self, it: &ItemView, pack: &[&ItemView]) -> u32 {
        let stack = it.stack.max(1);
        if it.equip_slots & (1 << SLOT_RIGHT_WEAPON) != 0 {
            return stack;
        }
        let before: u32 = pack
            .iter()
            .filter(|o| o.item < it.item && o.tag.eq_ignore_ascii_case(&it.tag))
            .map(|o| o.stack.max(1))
            .sum();
        stack.min((before + stack).saturating_sub(SPARES_KEPT))
    }

    /// (route-v145) How far an item of `tag` ranks above what `actor` wears
    /// in `slot`; `None` when it does not, or cannot be told.
    fn rank_gain(&self, actor: EntityId, slot: u8, tag: &str) -> Option<u32> {
        if !RANKED_SLOTS.contains(&slot) {
            return None;
        }
        let rank = gear_rank(tag)?;
        let held = match self.worn_now.get(&actor)?.get(&slot) {
            Some(worn) => gear_rank(worn)?,
            None => 0,
        };
        rank.checked_sub(held).filter(|gain| *gain > 0)
    }

    /// (route-v41) Whether the plan says an item with this tag is never sold.
    pub(super) fn unsold(&self, tag: &str) -> bool {
        self.unsold_items
            .iter()
            .any(|p| crate::goals::tag_matches(p, tag))
    }

    /// Priority 6z: read what the usable pack items are, a few a tick and each
    /// once (policy v19). The healing count and the store rule read these
    /// answers, and before this they came only when the leader was first low:
    /// until then a full pack counted as no healing at all, which a run from a
    /// save with credits read as a reason to walk to a store.
    pub(super) fn rule_know_the_pack(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let unread: Vec<ItemId> = f
            .inventory_items
            .iter()
            .chain(f.member_pack_items.iter())
            .filter(|it| {
                it.usable
                    && !self.cached_item_options.contains_key(&it.item)
                    && !self.options_asked.contains(&it.item)
            })
            .take(6)
            .map(|it| it.item)
            .collect();
        if unread.is_empty() {
            return None;
        }
        self.options_asked.extend(unread.iter().copied());
        Some(Decision {
            queries: unread
                .into_iter()
                .map(|item| Query::ItemOptions {
                    actor: f.leader,
                    item,
                })
                .collect(),
            reasons: vec![DecisionReason {
                code: "query_pack_options".to_string(),
                explanation: "reading what the usable pack items are".to_string(),
            }],
            ..Decision::default()
        })
    }

    /// Whether a store would be worth a visit: the pack holds few healing
    /// units and the party has credits (policy v15).
    pub(super) fn wants_store(&self) -> bool {
        // (route-v45) Also with credits to spare and a stock short of
        // [`HEAL_STOCK_UNITS`]: 20 to 30 medpacs are kept.
        ((self.heal_units < HEAL_WANT_UNITS && self.credits.is_some_and(|c| c > 0)
            || self.heal_units < HEAL_STOCK_UNITS
                && self.credits.is_some_and(|c| c >= RESTOCK_CREDITS))
            && !self.heal_trips_dry())
            || self.wants_credits()
    }

    /// (route-v41) A finite stock entry ordered in full is gone from the
    /// store: it is not ordered again (a refused `NoSuchItem` closed the
    /// Dantooine merchant's window after one advanced medpac, with the cheap
    /// medpacs unbought).
    fn note_stock_bought(&mut self, s: &cotoroid_protocol::StockView, count: u32) {
        if s.infinite || count < s.item.stack.max(1) {
            return;
        }
        if let Some(shop) = self.open_store.as_mut()
            && let Some(at) = shop.stock.iter().position(|x| x.item.item == s.item.item)
        {
            shop.stock.remove(at);
        }
    }

    /// (route-v39) Store visits ended with nothing to buy, with the healing
    /// units and credits as they are now, often enough that healing no
    /// longer draws the bot to a store.
    pub(super) fn heal_trips_dry(&self) -> bool {
        let (n, units, credits) = self.heal_dry_visits;
        n >= HEAL_DRY_VISITS && units == self.heal_units && Some(credits) == self.credits
    }

    /// (route-v39) A store visit ended with nothing more to buy.
    fn note_heal_dry_visit(&mut self) {
        if self.heal_units >= HEAL_WANT_UNITS {
            return;
        }
        let credits = self.credits.unwrap_or(0);
        let (n, units, seen) = self.heal_dry_visits;
        self.heal_dry_visits = if units == self.heal_units && seen == credits {
            (n + 1, units, seen)
        } else {
            (1, self.heal_units, credits)
        };
    }

    /// (route-v37) The `@credits` target of the milestone worked on.
    pub(super) fn credit_target(&self) -> Option<u32> {
        let g = self.goals.as_ref()?;
        let m = g.plan.milestones().get(g.current?)?;
        m.hints.iter().find_map(|h| match h {
            crate::goals::GoalHint::Credits(n) => Some(*n),
            _ => None,
        })
    }

    /// (route-v37) The party is short of the milestone's `@credits` and a
    /// store visit may still find something to sell (at most
    /// [`CREDIT_DRY_VISITS`] visits that sold nothing, per target).
    pub(super) fn wants_credits(&self) -> bool {
        self.credit_target().is_some_and(|t| {
            self.credits.is_some_and(|c| c < t)
                && (self.credit_dry_visits.1 != t || self.credit_dry_visits.0 < CREDIT_DRY_VISITS)
        })
    }

    /// (route-v45) Whether the pack item is an upgrade part: the game has
    /// listed it as fitting an upgrade slot of a party item (`UpgradeItem`,
    /// asked of the pack's gear at each store visit). The protocol flags no
    /// upgrade otherwise; one that fits nothing the party holds may be sold.
    fn maybe_upgrade(&self, it: &ItemView) -> bool {
        self.known_upgrades.contains(&it.tag.to_ascii_lowercase())
    }

    /// (route-v45) What the game's comparison says of a pack item for the
    /// living party: keep it when it is better for anyone or the comparison
    /// is not known, sell it when it is no better for everyone who could wear
    /// it (or illegal for all), ask when a member's options are not read.
    fn gear_verdict(&self, members: &[EntityId], it: &ItemView) -> GearVerdict {
        if members.is_empty() {
            return GearVerdict::Keep;
        }
        let mut unread = Vec::new();
        for &m in members {
            let Some(opts) = self.gear_options.get(&(m, it.item)) else {
                if !self.gear_asked.contains(&(m, it.item)) {
                    unread.push(m);
                } else {
                    return GearVerdict::Keep;
                }
                continue;
            };
            // (route-v150) The off hand is left empty on purpose
            // ([`WEARABLE_SLOTS`]), so nothing is kept for it: every spare
            // weapon beat Kreia's empty hand, and 4,300 credits' worth stayed
            // in the pack of a party with 27.
            let legal: Vec<_> = opts
                .equipment
                .iter()
                .filter(|e| e.legal && e.slot != SLOT_LEFT_WEAPON)
                .filter(|e| e.slot != SLOT_BODY || !self.bars_powers(m, it.base_item))
                .collect();
            // (route-v158) A weapon that could overtake the one in hand once
            // its empty upgrade slots are filled is kept as well.
            let room = i32::from(self.upgrade_room.get(&it.item).copied().unwrap_or(0))
                * UPGRADE_SLOT_WORTH;
            let promise = |slot: u8| if slot == SLOT_RIGHT_WEAPON { room } else { 0 };
            if legal.iter().any(|e| {
                e.comparison.is_some_and(|c| c + promise(e.slot) > 0)
                    || self.rank_gain(m, e.slot, &it.tag).is_some()
            }) {
                return GearVerdict::Keep;
            }
            if !legal.is_empty() && legal.iter().all(|e| e.comparison.is_none()) {
                return GearVerdict::Keep;
            }
        }
        match unread.first() {
            Some(&m) => GearVerdict::Ask(m),
            None => GearVerdict::Weak,
        }
    }

    /// (route-v192) Whether a weapon nobody present is better off with stays for
    /// the companions who are away: it is one of the best [`WEAPONS_KEPT`] of
    /// its kind (guns, melee) in the pack. The game compares gear only for
    /// people who are there, so one of those present is the yardstick; a weapon
    /// none of them may wield is ranked after the others. KotOR II sends HK-47
    /// alone into the droid factory: the party had scrapped every rifle he
    /// could have used, and he went in with a hold-out blaster. An error names
    /// the gear options to read first.
    fn kept_for_the_away(
        &self,
        members: &[EntityId],
        it: &ItemView,
        pack: &[&ItemView],
    ) -> Result<bool, (EntityId, Vec<ItemId>)> {
        let weapon = |i: &ItemView| i.equip_slots & (1 << SLOT_RIGHT_WEAPON) != 0;
        if !self.someone_away || !weapon(it) {
            return Ok(false);
        }
        let gun = |i: &ItemView| {
            GUN_BASES.contains(&i.base_item) || OTHER_GUN_BASES.contains(&i.base_item)
        };
        let rating = |m: EntityId, i: &ItemView| {
            let options = self.gear_options.get(&(m, i.item))?;
            let mut hand = options.equipment.iter();
            hand.find(|e| e.legal && e.slot == SLOT_RIGHT_WEAPON)?
                .comparison
        };
        let same: Vec<&ItemView> = pack
            .iter()
            .copied()
            .filter(|o| weapon(o) && gun(o) == gun(it) && !SABER_BASES.contains(&o.base_item))
            .collect();
        // The ranking needs the options of all of them.
        for &m in members {
            let unread: Vec<ItemId> = same
                .iter()
                .map(|o| o.item)
                .filter(|i| {
                    !self.gear_options.contains_key(&(m, *i)) && !self.gear_asked.contains(&(m, *i))
                })
                .collect();
            if !unread.is_empty() {
                return Err((m, unread));
            }
        }
        // One yardstick for all: who may wield the most of them.
        let judge = members
            .iter()
            .copied()
            .max_by_key(|m| same.iter().filter(|o| rating(*m, o).is_some()).count());
        let rank = |o: &ItemView| {
            (
                judge.and_then(|m| rating(m, o)),
                std::cmp::Reverse(o.item.0),
            )
        };
        let better = same.iter().filter(|o| rank(o) > rank(it)).count();
        Ok(better < WEAPONS_KEPT)
    }

    /// (route-v37, route-v45, route-v158) The next step of selling: known junk
    /// ([`JUNK_BASES`]), or gear that is weak for the whole party (a weapon
    /// with its empty upgrade slots counted in, other gear above
    /// [`SPARES_KEPT`]); never what is usable, heals, is an upgrade part or a
    /// lightsaber, is read by a script of the route or kept by the plan. Its
    /// price and count; or the options of gear to read first.
    pub(super) fn sale_pick(
        &self,
        offers: &[cotoroid_protocol::PackOffer],
        pack: &[&ItemView],
        members: &[EntityId],
    ) -> SalePick {
        let mut ask: Option<(EntityId, Vec<ItemId>)> = None;
        for o in offers {
            if o.refusal.is_some() || o.price == 0 {
                continue;
            }
            let Some(it) = pack.iter().find(|it| it.item == o.item) else {
                continue;
            };
            let tag = it.tag.to_ascii_lowercase();
            if self.goals.as_ref().is_some_and(|g| g.plan.sells(&tag)) {
                return SalePick::Sell(o.item, o.price, it.stack.max(1));
            }
            let kept = it.usable
                || self.maybe_upgrade(it)
                || self.route_items.contains(&tag)
                || self.unsold(&tag)
                || self
                    .cached_item_options
                    .get(&it.item)
                    .is_some_and(|opt| opt.use_category == ItemUseCategory::HealingItem);
            if kept {
                continue;
            }
            // Junk: no slot takes it, so no comparison is needed.
            if it.equip_slots == 0 {
                if JUNK_BASES.contains(&it.base_item) {
                    return SalePick::Sell(o.item, o.price, it.stack.max(1));
                }
                continue;
            }
            let count = self.surplus(it, pack);
            if count == 0 || SABER_BASES.contains(&it.base_item) {
                continue;
            }
            match self.gear_verdict(members, it) {
                GearVerdict::Weak => match self.kept_for_the_away(members, it, pack) {
                    Ok(false) => return SalePick::Sell(o.item, o.price, count),
                    Ok(true) => {}
                    Err((m, items)) => return SalePick::Ask(m, items),
                },
                GearVerdict::Keep => {}
                GearVerdict::Ask(m) => match &mut ask {
                    Some((a, items)) if *a == m => items.push(it.item),
                    Some(_) => {}
                    None => ask = Some((m, vec![it.item])),
                },
            }
        }
        match ask {
            Some((m, items)) => SalePick::Ask(m, items),
            None => SalePick::None,
        }
    }

    /// (route-v166) Whether spare gear goes to the workbench, not to a store.
    pub(super) fn breaks_down(&self) -> bool {
        self.crafts && self.credits.is_some_and(|c| c >= BREAK_DOWN_CREDITS)
    }

    /// What may be spent: the credits above the milestone's `@credits`.
    fn spendable(&self, credits: u32) -> u32 {
        credits.saturating_sub(self.credit_target().unwrap_or(0))
    }

    /// One step at an open store: ask what the stock heals with, buy the
    /// healing it can pay for (the dearest first, up to the target), close
    /// the window.
    pub(super) fn shop(
        &mut self,
        leader: EntityId,
        pack: &[&ItemView],
        members: &[EntityId],
    ) -> Option<Decision> {
        let credits = self.credits.unwrap_or(0);
        let shop = self.open_store.as_mut()?;
        shop.ticks += 1;
        let (store, sells, failed, ticks, bought) =
            (shop.store, shop.sells, shop.failed, shop.ticks, shop.bought);
        let stock = shop.stock.clone();
        let (buys, offers_asked, offers) = (shop.buys, shop.offers_asked, shop.offers.clone());
        let step = |code: &str, explanation: String, commands: Vec<CoreCommand>| Decision {
            queries: Vec::new(),
            commands,
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation,
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: Some(GoalInfo {
                kind: "shop".to_string(),
                target_node: None,
                entity_id: Some(store),
                summary: "at a store".to_string(),
            }),
        };
        let close = |why: &str| {
            step(
                "close_store",
                format!("closing the store: {why}"),
                vec![CoreCommand::CloseStore { actor: leader }],
            )
        };
        if failed || ticks > SHOP_MAX_TICKS || !sells {
            return Some(close("a trade was refused, or nothing is for sale"));
        }
        // (route-v125) The pack's new items as well: a store that opened again
        // at once sold the bot its thirty medpacs twice, for the first thirty
        // were not yet known to heal.
        let unread = pack
            .iter()
            .filter(|it| it.usable && !self.options_asked.contains(&it.item))
            .map(|it| it.item);
        let unknown: Vec<ItemId> = stock
            .iter()
            .map(|s| s.item.item)
            .chain(unread)
            .filter(|item| {
                !self.cached_item_options.contains_key(item) && !self.stock_probed.contains(item)
            })
            .collect();
        if !unknown.is_empty() {
            self.stock_probed.extend(unknown.iter().copied());
            let mut d = step(
                "query_stock_options",
                "asking what the stock does".to_string(),
                Vec::new(),
            );
            d.queries = unknown
                .into_iter()
                .map(|item| Query::ItemOptions {
                    actor: leader,
                    item,
                })
                .collect();
            return Some(d);
        }
        // (route-v37, route-v45) At every visit the store buys, sell what
        // nothing needs (junk, and gear that is weak for the whole party),
        // a stack at a time, before anything is bought.
        let target = self.credit_target().filter(|t| credits < *t);
        if buys {
            if !offers_asked {
                if let Some(shop) = self.open_store.as_mut() {
                    shop.offers_asked = true;
                }
                let mut d = step(
                    "query_store_offers",
                    "asking what the store pays for the pack".to_string(),
                    Vec::new(),
                );
                d.queries = vec![Query::Store { store }];
                // (route-v45) What fits the upgrade slots of the pack's gear
                // is kept.
                d.queries.extend(
                    pack.iter()
                        .filter(|it| it.equip_slots != 0)
                        .map(|it| Query::UpgradeItem { item: it.item }),
                );
                return Some(d);
            }
            // (route-v166) With money enough, spare gear is worth more as the
            // pieces a workbench makes upgrades of.
            let offers: Vec<_> = if self.breaks_down() {
                let gear = |i| pack.iter().any(|it| it.item == i && it.equip_slots != 0);
                let sold = |i| {
                    pack.iter().any(|it| {
                        let tag = it.tag.to_ascii_lowercase();
                        it.item == i && self.goals.as_ref().is_some_and(|g| g.plan.sells(&tag))
                    })
                };
                offers
                    .into_iter()
                    .filter(|o| !gear(o.item) || sold(o.item))
                    .collect()
            } else {
                offers
            };
            match self.sale_pick(&offers, pack, members) {
                SalePick::Sell(item, price, count) => {
                    if let Some(shop) = self.open_store.as_mut() {
                        shop.offers.retain(|o| o.item != item);
                        shop.sold_for_credits = true;
                    }
                    return Some(step(
                        "sell_spare",
                        format!("selling {item:?} for {price} credits"),
                        vec![CoreCommand::Sell {
                            actor: leader,
                            store,
                            item,
                            count,
                        }],
                    ));
                }
                SalePick::Ask(actor, items) => {
                    for item in &items {
                        self.gear_pending.insert(*item, actor);
                        self.gear_asked.insert((actor, *item));
                    }
                    let mut d = step(
                        "query_sale_options",
                        format!("reading the gear options for {actor:?} before selling"),
                        Vec::new(),
                    );
                    d.queries = items
                        .into_iter()
                        .map(|item| Query::ItemOptions { actor, item })
                        .collect();
                    return Some(d);
                }
                SalePick::None => {}
            }
        }
        if let Some(target) = target {
            let sold = self.open_store.as_ref().is_some_and(|s| s.sold_for_credits);
            if !sold {
                let (n, t) = self.credit_dry_visits;
                self.credit_dry_visits = if t == target { (n + 1, t) } else { (1, target) };
            }
            return Some(close("nothing more to sell toward the credits wanted"));
        }
        let credits = self.spendable(credits);
        let want = HEAL_STOCK_UNITS
            .saturating_sub(self.heal_units.min(HEAL_STOCK_UNITS))
            .saturating_sub(bought);
        let mut healing: Vec<&cotoroid_protocol::StockView> = stock
            .iter()
            .filter(|s| {
                s.price > 0
                    && self
                        .cached_item_options
                        .get(&s.item.item)
                        .is_some_and(|o| o.use_category == ItemUseCategory::HealingItem)
            })
            .collect();
        healing.sort_by_key(|s| std::cmp::Reverse(s.price));
        for s in healing {
            let cap = if s.infinite {
                ORDER_UNITS
            } else {
                s.item.stack
            };
            let count = (credits / s.price).min(want).min(cap);
            if count > 0 {
                self.note_stock_bought(s, count);
                return Some(step(
                    "buy_healing",
                    format!("buying {count} of {:?} at {} each", s.item.item, s.price),
                    vec![CoreCommand::Buy {
                        actor: leader,
                        store,
                        item: s.item.item,
                        count,
                    }],
                ));
            }
        }
        // A few cures, once the healing wanted is bought (route-v22).
        let cures_held: u32 = pack
            .iter()
            .filter(|it| self.is_cure(it.item))
            .map(|it| it.stack.max(1))
            .sum();
        let cure_want = CURE_BUY_TARGET.saturating_sub(cures_held);
        if cure_want > 0
            && let Some(s) = stock
                .iter()
                .filter(|s| s.price > 0 && self.is_cure(s.item.item))
                .min_by_key(|s| s.price)
        {
            let cap = if s.infinite {
                ORDER_UNITS
            } else {
                s.item.stack
            };
            let count = (credits / s.price).min(cure_want).min(cap);
            if count > 0 {
                self.note_stock_bought(s, count);
                return Some(step(
                    "buy_cure",
                    format!("buying {count} of {:?} at {} each", s.item.item, s.price),
                    vec![CoreCommand::Buy {
                        actor: leader,
                        store,
                        item: s.item.item,
                        count,
                    }],
                ));
            }
        }
        // (route-v31) Items the plan's `@buy` words want held from here on.
        for (tag, want) in self.plan_buys() {
            let held: u32 = pack
                .iter()
                .filter(|it| it.tag.eq_ignore_ascii_case(&tag))
                .map(|it| it.stack.max(1))
                .sum();
            let need = want.saturating_sub(held);
            if need == 0 {
                continue;
            }
            if let Some(s) = stock
                .iter()
                .filter(|s| s.price > 0 && s.item.tag.eq_ignore_ascii_case(&tag))
                .min_by_key(|s| s.price)
            {
                let cap = if s.infinite {
                    ORDER_UNITS
                } else {
                    s.item.stack
                };
                let count = (credits / s.price).min(need).min(cap);
                if count > 0 {
                    self.note_stock_bought(s, count);
                    return Some(step(
                        "buy_plan_item",
                        format!("buying {count} of {tag} at {} each", s.price),
                        vec![CoreCommand::Buy {
                            actor: leader,
                            store,
                            item: s.item.item,
                            count,
                        }],
                    ));
                }
            }
        }
        // (route-v86) Armour and weapons better than what a member wears.
        match self.gear_pick(&stock, members, credits) {
            GearPick::Ask(actor, items) => {
                for item in &items {
                    self.gear_pending.insert(*item, actor);
                }
                let mut d = step(
                    "query_stock_gear",
                    format!("asking what the stock is worth to {actor:?}"),
                    Vec::new(),
                );
                d.queries = items
                    .into_iter()
                    .map(|item| Query::ItemOptions { actor, item })
                    .collect();
                if let Some(shop) = self.open_store.as_mut() {
                    shop.gear_asked.insert(actor);
                }
                return Some(d);
            }
            GearPick::Buy {
                actor,
                slot,
                item,
                price,
            } => {
                if let Some(shop) = self.open_store.as_mut() {
                    shop.gear_bought.insert((actor, slot));
                }
                if let Some(s) = stock.iter().find(|s| s.item.item == item) {
                    self.note_stock_bought(s, 1);
                }
                return Some(step(
                    "buy_gear",
                    format!("buying {item:?} at {price} for slot {slot} of {actor:?}"),
                    vec![CoreCommand::Buy {
                        actor: leader,
                        store,
                        item,
                        count: 1,
                    }],
                ));
            }
            GearPick::None => {}
        }
        self.note_heal_dry_visit();
        Some(close("nothing more to buy"))
    }

    /// (route-v86) The gear to buy next: for each member in turn (the leader
    /// first) the body armour, then the main-hand weapon, that the game's
    /// comparison rates highest above what the member wears, among those it
    /// could wear and `credits` pay for; one of each a visit. The options of a
    /// member are asked for first: an item has one answer at a time.
    fn gear_pick(
        &self,
        stock: &[cotoroid_protocol::StockView],
        members: &[EntityId],
        credits: u32,
    ) -> GearPick {
        let Some(shop) = self.open_store.as_ref() else {
            return GearPick::None;
        };
        for &actor in members {
            let wanted: Vec<u8> = [SLOT_BODY, SLOT_RIGHT_WEAPON]
                .into_iter()
                .chain(RANKED_SLOTS)
                .filter(|slot| !shop.gear_bought.contains(&(actor, *slot)))
                .collect();
            let fits = |s: &cotoroid_protocol::StockView, slot: u8| {
                s.item.equip_slots & (1 << slot) != 0
                    && (slot != SLOT_BODY || !self.bars_powers(actor, s.item.base_item))
                    && s.price > 0
                    && s.price <= credits
                    // (route-v145) What only its number speaks for costs half
                    // of the credits at most.
                    && (!RANKED_SLOTS.contains(&slot)
                        || s.price <= credits / 2
                            && self.rank_gain(actor, slot, &s.item.tag).is_some())
            };
            if !shop.gear_asked.contains(&actor) {
                let ask: Vec<ItemId> = stock
                    .iter()
                    .filter(|s| wanted.iter().any(|slot| fits(s, *slot)))
                    .map(|s| s.item.item)
                    .collect();
                if !ask.is_empty() {
                    return GearPick::Ask(actor, ask);
                }
                continue;
            }
            for slot in wanted {
                let best = stock
                    .iter()
                    .filter(|s| fits(s, slot))
                    .filter_map(|s| {
                        let compared = self
                            .gear_options
                            .get(&(actor, s.item.item))?
                            .equipment
                            .iter()
                            .find(|e| e.slot == slot)?
                            .comparison?;
                        let worth = if RANKED_SLOTS.contains(&slot) {
                            self.rank_gain(actor, slot, &s.item.tag)
                                .and_then(|gain| i32::try_from(gain).ok())?
                        } else {
                            Some(compared).filter(|c| *c > 0)?
                        };
                        Some((worth, std::cmp::Reverse(s.price), s))
                    })
                    .max_by_key(|(worth, price, s)| {
                        (*worth, *price, std::cmp::Reverse(s.item.item.0))
                    });
                if let Some((_, _, s)) = best {
                    return GearPick::Buy {
                        actor,
                        slot,
                        item: s.item.item,
                        price: s.price,
                    };
                }
            }
        }
        GearPick::None
    }

    /// (route-v86) The store is closed: what was read of its stock was read of
    /// goods not yet bought, which nobody may wear. An item bought may keep
    /// its number, so its options are read afresh.
    pub(super) fn forget_stock(&mut self) {
        let Some(shop) = self.open_store.take() else {
            return;
        };
        self.gear_options
            .retain(|(_, item), _| !shop.offered.contains(item));
        self.gear_asked
            .retain(|(_, item)| !shop.offered.contains(item));
        self.gear_pending
            .retain(|item, _| !shop.offered.contains(item));
    }

    /// (route-v31) The `@buy` words of the milestones up to the one worked
    /// on: item tag and the count to hold.
    pub(super) fn plan_buys(&self) -> Vec<(String, u32)> {
        let Some(g) = self.goals.as_ref() else {
            return Vec::new();
        };
        let upto = g.current.map_or(0, |i| i + 1);
        g.plan.milestones()[..upto.min(g.plan.milestones().len())]
            .iter()
            .flat_map(|m| m.hints.iter())
            .filter_map(|h| match h {
                crate::goals::GoalHint::Buy { tag, count } => Some((tag.clone(), *count)),
                _ => None,
            })
            .collect()
    }

    pub(super) fn rule_open_store(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let inventory_items = &f.inventory_items;
        let members: Vec<EntityId> = std::iter::once(leader)
            .chain(
                obs.snapshot
                    .control
                    .party
                    .iter()
                    .copied()
                    .filter(|m| *m != leader),
            )
            .filter(|m| f.member_statuses.get(m).is_none_or(|s| s.alive))
            .collect();
        // Priority 4b (policy v15): a store window is open. Healing is bought
        // with the party's credits, then the window is closed.
        if self.open_store.is_some()
            && obs.snapshot.dialogue.is_none()
            && let Some(decision) = self.shop(leader, inventory_items, &members)
        {
            return Some(decision);
        }
        None
    }
}

/// (route-v45) What the comparison says of a pack item for the party.
enum GearVerdict {
    /// Better for someone, or not known: keep it.
    Keep,
    /// No better for anyone who could wear it: sell it.
    Weak,
    /// The options of this member are not read.
    Ask(EntityId),
}

/// (route-v86) The next step of buying gear at an open store.
enum GearPick {
    /// Read the options of these stock items for this member first.
    Ask(EntityId, Vec<ItemId>),
    Buy {
        actor: EntityId,
        slot: u8,
        item: ItemId,
        price: u32,
    },
    None,
}

/// (route-v45) The next step of selling at an open store.
pub(super) enum SalePick {
    Sell(ItemId, u32, u32),
    Ask(EntityId, Vec<ItemId>),
    None,
}

#[cfg(test)]
mod tests {
    use super::gear_rank;

    #[test]
    fn numbered_gear_ranks_by_its_number() {
        assert!(gear_rank("A_Belt_24") > gear_rank("a_belt_03"));
        assert!(gear_rank("e_imp3_02") > gear_rank("e_imp1_02"));
        assert!(gear_rank("e_imp1_04") > gear_rank("e_imp3_02"));
        assert_eq!(gear_rank("a_shield_02"), None);
        assert_eq!(gear_rank("g_i_implant301"), None);
        assert_eq!(gear_rank("a_belt_x1"), None);
    }
}
