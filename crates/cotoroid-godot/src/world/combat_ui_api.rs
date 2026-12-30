// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat-interface calls of `CotoroidWorld` (protocol v35, ADR-0047):
//! queued attacks, powers and items (orders), the party's combat status, the
//! attack preview, the quickbar and the notices of the combat HUD. Glue only:
//! the stepper holds the logic (`stepper/combat_ui.rs`) and the core decides
//! every outcome. Entities are frontend entity indices throughout; every
//! dictionary carries every key.

use cotoroid_protocol::{CommandId, HintReason, ItemId, QueueMode};
use godot::prelude::*;

use super::actions_api::{mode_of, mode_word};
use super::{CotoroidWorld, saturating_i64, to_vector3};
use crate::stepper::{
    ActionRow, CombatRow, HintRow, HintUse, PreviewRow, QuickbarRow, damage_type_name, queue_of,
    verdict_word,
};

fn command_id<E>(r: Result<CommandId, E>) -> i64 {
    r.map_or(-1, |id| saturating_i64(id.0))
}

/// The queue word of a command that is not an item use: `free` is refused.
fn queue_not_free(word: &GString) -> Option<QueueMode> {
    queue_of(&word.to_string()).filter(|q| *q != QueueMode::Free)
}

fn text(s: &str) -> Variant {
    GString::from(s).to_variant()
}

fn index_or(i: Option<usize>) -> i64 {
    i.and_then(|i| i64::try_from(i).ok()).unwrap_or(-1)
}

fn action_dict(a: Option<&ActionRow>) -> VarDictionary {
    let mut d = VarDictionary::new();
    let Some(a) = a else {
        return d;
    };
    d.set("action", saturating_i64(a.action));
    d.set("kind", &text(a.kind));
    d.set("target", index_or(a.target));
    d.set("power", a.power.map_or(-1, i64::from));
    d.set("mode", &text(a.mode.map_or("", mode_word)));
    d.set("item", a.item.map_or(-1, |i| i64::from(i.0)));
    d.set("order", a.order);
    if let Some(p) = a.point {
        d.set("point", to_vector3(p));
    }
    d
}

fn status_dict(r: &CombatRow) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("entity", index_or(r.entity));
    d.set("leader", r.leader);
    d.set("player", r.player);
    d.set("alive", r.alive);
    d.set("tag", &text(&r.tag));
    d.set("name", &text(&r.name));
    d.set("hp", i64::from(r.hp));
    d.set("max_hp", i64::from(r.max_hp));
    d.set("fp", i64::from(r.fp));
    d.set("max_fp", i64::from(r.max_fp));
    d.set("in_combat", r.in_combat);
    d.set("current", &action_dict(r.current.as_ref()));
    d.set("resumes", &action_dict(r.resumes.as_ref()));
    d.set("has_round", r.round.is_some());
    d.set(
        "round_start",
        r.round.map_or(0, |x| saturating_i64(x.start)),
    );
    d.set("round_hit", r.round.map_or(0, |x| saturating_i64(x.hit)));
    d.set(
        "round_visual_end",
        r.round
            .and_then(|x| x.visual_end)
            .map_or(-1, saturating_i64),
    );
    d.set("round_end", r.round.map_or(0, |x| saturating_i64(x.end)));
    let mut orders: Array<VarDictionary> = Array::new();
    for o in &r.orders {
        orders.push(&action_dict(Some(o)));
    }
    d.set("orders", &orders);
    d.set(
        "next_free_item",
        r.next_free_item.map_or(-1, saturating_i64),
    );
    d.set("tick", saturating_i64(r.tick));
    d
}

/// What an `armed_use()` dictionary judges: a power or an item by `id`, else
/// the weapon with its `mode` word ("" or missing for a plain attack).
fn hint_use(d: &VarDictionary) -> Option<HintUse> {
    let word = |key: &str| {
        d.get(key)
            .and_then(|v| v.try_to::<GString>().ok())
            .map(|g| g.to_string())
            .unwrap_or_default()
    };
    let id = d
        .get("id")
        .and_then(|v| v.try_to::<i64>().ok())
        .unwrap_or(-1);
    match word("kind").as_str() {
        "power" => i32::try_from(id).ok().map(HintUse::Power),
        "item" => u32::try_from(id).ok().map(|i| HintUse::Item(ItemId(i))),
        _ => {
            let mode = word("mode");
            if mode.is_empty() {
                Some(HintUse::Weapon(None))
            } else {
                mode_of(&mode).map(|m| HintUse::Weapon(Some(m)))
            }
        }
    }
}

/// The hint dictionary: every key is present, empty or zero when `result` is
/// an `Err`.
fn hint_dict(result: &Result<HintRow, String>) -> VarDictionary {
    let mut d = VarDictionary::new();
    let row = result.as_ref().ok();
    d.set("ok", row.is_some());
    d.set(
        "refusal",
        &text(result.as_ref().err().map_or("", String::as_str)),
    );
    d.set(
        "verdict",
        &text(row.map_or("full", |r| verdict_word(r.view.verdict))),
    );
    d.set(
        "removed_percent",
        row.map_or(0, |r| i64::from(r.view.removed_percent)),
    );
    d.set(
        "expected",
        row.and_then(|r| r.view.expected).map_or(-1, i64::from),
    );
    d.set("text", &text(row.map_or("", |r| r.line.as_str())));
    let mut reasons: Array<VarDictionary> = Array::new();
    if let Some(r) = row {
        for reason in &r.view.reasons {
            reasons.push(&reason_dict(reason));
        }
    }
    d.set("reasons", &reasons);
    let mut better = VarDictionary::new();
    if let Some(b) = row.and_then(|r| r.better.as_ref()) {
        better.set("kind", &text(b.kind));
        better.set("id", b.id);
        better.set("name", &text(&b.name));
    }
    d.set("better", &better);
    d
}

fn reason_dict(reason: &HintReason) -> VarDictionary {
    let mut d = VarDictionary::new();
    let (kind, damage_type) = match *reason {
        HintReason::Shield { damage_type } => ("shield", Some(damage_type)),
        HintReason::Immune { damage_type } => ("immune", Some(damage_type)),
        HintReason::Resisted { amount } => {
            d.set("amount", i64::from(amount));
            ("resisted", None)
        }
        HintReason::DamageReduction { amount } => {
            d.set("amount", i64::from(amount));
            ("damage_reduction", None)
        }
        HintReason::Deflected => ("deflected", None),
        HintReason::ForceResisted { percent } => {
            d.set("percent", i64::from(percent));
            ("force_resisted", None)
        }
        HintReason::SpellImmune => ("spell_immune", None),
        HintReason::EffectImmune { immunity_type } => {
            d.set("immunity_type", i64::from(immunity_type));
            ("effect_immune", None)
        }
        _ => ("other", None),
    };
    d.set("kind", &text(kind));
    if let Some(bits) = damage_type {
        d.set("damage_type_name", &text(&damage_type_name(bits)));
    }
    d
}

/// The preview dictionary: every key is present, zero or empty when `result`
/// is an `Err`.
fn preview_dict(result: &Result<PreviewRow, String>) -> VarDictionary {
    let mut d = VarDictionary::new();
    let v = result.as_ref().ok().map(|r| &r.view);
    let n = |x: Option<u32>| x.map_or(0, i64::from);
    d.set("ok", v.is_some());
    d.set(
        "refusal",
        &text(result.as_ref().err().map_or("", String::as_str)),
    );
    d.set("hit_percent", n(v.map(|v| v.hit_percent)));
    d.set("attack_bonus", v.map_or(0, |v| i64::from(v.attack_bonus)));
    d.set("defence", v.map_or(0, |v| i64::from(v.defence)));
    d.set("needed_roll", n(v.map(|v| v.needed_roll)));
    d.set("miss_percent", n(v.map(|v| v.miss_percent)));
    d.set("assured", v.is_some_and(|v| v.assured));
    d.set("deflected", v.is_some_and(|v| v.deflected));
    d.set("damage_min", v.map_or(0, |v| i64::from(v.damage.min)));
    d.set("damage_max", v.map_or(0, |v| i64::from(v.damage.max)));
    d.set("threat_from", n(v.map(|v| v.threat_from)));
    d.set("critical_multiplier", n(v.map(|v| v.critical_multiplier)));
    d.set(
        "critical_min",
        v.map_or(0, |v| i64::from(v.critical_damage.min)),
    );
    d.set(
        "critical_max",
        v.map_or(0, |v| i64::from(v.critical_damage.max)),
    );
    d.set("critical_percent", n(v.map(|v| v.critical_percent)));
    d.set("attacks", n(v.map(|v| v.attacks)));
    d.set("ranged", v.is_some_and(|v| v.ranged));
    d.set("mode", &text(v.and_then(|v| v.mode).map_or("", mode_word)));
    let mut terms: Array<VarDictionary> = Array::new();
    if let Ok(row) = result {
        for t in &row.terms {
            let mut td = VarDictionary::new();
            td.set("kind", &text(t.kind));
            td.set("source", &text(&t.source));
            td.set("value", i64::from(t.value));
            terms.push(&td);
        }
    }
    d.set("terms", &terms);
    d
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Queues `Attack` of the leader on entity `target` with `queue`
    /// (`replace`, `append` or `order`). Returns the command's id, or -1.
    #[func]
    fn attack_queued(&mut self, target: i64, queue: GString) -> i64 {
        let (Some(s), Ok(target), Some(queue)) = (
            self.stepper.as_mut(),
            usize::try_from(target),
            queue_not_free(&queue),
        ) else {
            return -1;
        };
        command_id(s.attack_queued(target, queue))
    }

    /// Queues `ModeAttack` of the leader (`mode` as `mode_attack` takes it)
    /// with `queue`. Returns the command's id, or -1.
    #[func]
    fn mode_attack_queued(&mut self, mode: GString, target: i64, queue: GString) -> i64 {
        let (Some(s), Some(mode), Ok(target), Some(queue)) = (
            self.stepper.as_mut(),
            mode_of(&mode.to_string()),
            usize::try_from(target),
            queue_not_free(&queue),
        ) else {
            return -1;
        };
        command_id(s.mode_attack_queued(mode, target, queue))
    }

    /// Queues `CastPower` of the leader at entity `target` (below 0: the
    /// leader itself) with `queue`. Returns the command's id, or -1.
    #[func]
    fn cast_power_queued(&mut self, power: i64, target: i64, queue: GString) -> i64 {
        let (Some(s), Ok(power), Some(queue)) = (
            self.stepper.as_mut(),
            i32::try_from(power),
            queue_not_free(&queue),
        ) else {
            return -1;
        };
        command_id(s.cast_power_queued(power, usize::try_from(target).ok(), queue))
    }

    /// Queues `UseItem` of the leader at entity `target` (below 0: the
    /// leader itself) with `queue` (`replace`, `append`, `order` or `free`).
    /// Returns the command's id, or -1.
    #[func]
    fn use_item_queued(&mut self, item: i64, target: i64, queue: GString) -> i64 {
        let (Some(s), Ok(item), Some(queue)) = (
            self.stepper.as_mut(),
            u32::try_from(item),
            queue_of(&queue.to_string()),
        ) else {
            return -1;
        };
        command_id(s.use_item_queued(ItemId(item), usize::try_from(target).ok(), queue))
    }

    /// Queues `UseItemAt` of the leader at a place on the floor, with `queue`.
    /// Returns the command's id, or -1.
    #[func]
    fn use_item_at_queued(&mut self, item: i64, point: Vector3, queue: GString) -> i64 {
        let (Some(s), Ok(item), Some(queue)) = (
            self.stepper.as_mut(),
            u32::try_from(item),
            queue_not_free(&queue),
        ) else {
            return -1;
        };
        let point = [f64::from(point.x), f64::from(point.y), f64::from(point.z)];
        command_id(s.use_item_at_queued(ItemId(item), point, queue))
    }

    /// The sphere power `spell` reaches when the leader uses it: `radius` in
    /// metres and `on_caster`, or an empty dictionary when it has none to
    /// draw. It runs a script on a copy of the world: call it once per power.
    #[func]
    fn power_area(&self, spell: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let (Some(s), Ok(spell)) = (self.stepper.as_ref(), i32::try_from(spell))
            && let Some((radius, on_caster)) = s.power_area(spell)
        {
            d.set("radius", radius);
            d.set("on_caster", on_caster);
        }
        d
    }

    /// Who would be hit if the leader threw something with power `spell`,
    /// which reaches `radius` metres, at `point` now, by index: friend and foe
    /// (ADR-0047 amendment 9). For every frame in which the player aims: the
    /// answer is kept while the same people are in reach.
    #[func]
    fn struck_at(&mut self, spell: i64, point: Vector3, radius: f64) -> PackedInt32Array {
        let (Some(s), Ok(spell)) = (self.stepper.as_ref(), i32::try_from(spell)) else {
            return PackedInt32Array::new();
        };
        let point = [f64::from(point.x), f64::from(point.y), f64::from(point.z)];
        let struck = self.strikes.look(s, spell, point, radius);
        struck
            .iter()
            .filter_map(|i| i32::try_from(*i).ok())
            .collect()
    }

    /// Nothing is aimed any more: the next [`Self::struck_at`] asks afresh.
    #[func]
    fn stop_aiming(&mut self) {
        self.strikes.stop();
    }

    /// Queues `ClearOrders`: `actor` below 0 is the leader; `action` below 0
    /// clears every order of the actor, else the order with that action id.
    /// Returns the command's id, or -1.
    #[func]
    fn clear_orders(&mut self, actor: i64, action: i64) -> i64 {
        let Some(s) = self.stepper.as_mut() else {
            return -1;
        };
        command_id(s.clear_orders(usize::try_from(actor).ok(), u64::try_from(action).ok()))
    }

    /// One row per party member, in party order: `entity`, `leader`, `player`,
    /// `alive`, `tag`, `hp`, `max_hp`, `fp`, `max_fp`, `in_combat`, `current`
    /// (an action row, empty when idle), `has_round`, `round_start`,
    /// `round_hit`, `round_visual_end` (-1 for none), `round_end`, `orders`
    /// (action rows, next first), `next_free_item` (-1: one is allowed now,
    /// else the tick) and `tick`. An action row has `action`, `kind`
    /// (`attack`, `cast`, `item`, `other`), `target`, `power`, `mode` and
    /// `item`.
    #[func]
    fn combat_status(&self) -> Array<VarDictionary> {
        // The HUD asks every frame: the rows are built once until the world changes.
        // Callers only read them.
        let key = self
            .stepper
            .as_ref()
            .map(crate::stepper::Stepper::world_changes);
        if let Some((kept_key, kept)) = self.combat_status_array.borrow().as_ref()
            && Some(*kept_key) == key
        {
            return kept.clone();
        }
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref() {
            for r in &s.combat_status() {
                out.push(&status_dict(r));
            }
        }
        if let Some(key) = key {
            *self.combat_status_array.borrow_mut() = Some((key, out.clone()));
        }
        out
    }

    /// What the leader's attack on entity `target` would do, with `mode` as
    /// `mode_attack` takes it ("" for a plain attack). `ok`, then either
    /// `refusal` or the numbers and `terms`; every key is always present.
    #[func]
    fn attack_preview(&self, target: i64, mode: GString) -> VarDictionary {
        let mode_text = mode.to_string();
        let result = match (self.stepper.as_ref(), usize::try_from(target)) {
            (Some(s), Ok(index)) => {
                if mode_text.is_empty() {
                    s.attack_preview(index, None)
                } else if let Some(m) = mode_of(&mode_text) {
                    s.attack_preview(index, Some(m))
                } else {
                    Err("unknown_mode".to_owned())
                }
            }
            (Some(_), Err(_)) => Err("unknown_target".to_owned()),
            (None, _) => Err("no_world".to_owned()),
        };
        preview_dict(&result)
    }

    /// (ADR-0047 am. 4) Whether the leader's `use_` on entity `target` would be
    /// wasted on the target's defences. `use_` is what `armed_use()` of the
    /// actions panel gives: `{}` or `{"kind":"attack","mode":...}` for the
    /// weapon, `{"kind":"power","id":N}` or `{"kind":"item","id":N}`. `ok`, then
    /// either `refusal` or `verdict` (`full`, `reduced`, `wasted`), `reasons`
    /// (rows of `kind` plus `damage_type_name`, `amount`, `percent` or
    /// `immunity_type` where they apply), `removed_percent`, `expected` (-1
    /// for none), `better` (`kind`, `id`, `name`, or empty) and `text`, one
    /// ready line ("" for a full verdict). Every key is always present.
    #[func]
    fn attack_effectiveness(&self, target: i64, use_: VarDictionary) -> VarDictionary {
        let result = match (self.stepper.as_ref(), usize::try_from(target)) {
            (Some(s), Ok(index)) => match hint_use(&use_) {
                Some(u) => s.attack_effectiveness(index, u),
                None => Err("unknown_use".to_owned()),
            },
            (Some(_), Err(_)) => Err("unknown_target".to_owned()),
            (None, _) => Err("no_world".to_owned()),
        };
        hint_dict(&result)
    }

    /// The leader's quickbar, in the core's order: `base_item`, `power`,
    /// `count`, `item`, `hostile`, `thrown`, `name`, `icon` (an absolute
    /// path, "" for none) and `body` ("droid" for an item made for droids
    /// only, "living" for one the living only use, "" for anyone).
    #[func]
    fn quickbar(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(s) = self.stepper.as_ref() else {
            return out;
        };
        for QuickbarRow {
            entry,
            name,
            icon_resref,
            body_fit,
        } in s.quickbar()
        {
            let mut d = VarDictionary::new();
            d.set("base_item", i64::from(entry.base_item));
            d.set("power", i64::from(entry.power));
            d.set("count", i64::from(entry.count));
            d.set("item", i64::from(entry.item.0));
            d.set("hostile", entry.hostile);
            d.set("thrown", entry.thrown);
            d.set("healing", entry.healing);
            d.set("self_only", entry.self_only);
            d.set("group", entry.group.word());
            d.set("name", &text(&name));
            d.set("icon", &self.icon_file_path(icon_resref.as_deref()));
            d.set(
                "body",
                match body_fit {
                    2 => "droid",
                    1 => "living",
                    _ => "",
                },
            );
            out.push(&d);
        }
        out
    }

    /// Whether the leader is a droid: its quick slots offer the items made
    /// for droids, the living's those made for the living.
    #[func]
    fn leader_is_droid(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(crate::stepper::Stepper::leader_is_droid)
    }

    /// Why command `id` was rejected: the reason's name (for example
    /// `CannotUse(ItemThisRound)`), or "" when it was not rejected or has not
    /// been stepped yet.
    #[func]
    fn command_reject_reason(&self, id: i64) -> GString {
        match (self.stepper.as_ref(), u64::try_from(id)) {
            (Some(s), Ok(id)) => GString::from(s.command_reject_reason(CommandId(id)).as_str()),
            _ => GString::new(),
        }
    }

    /// The combat notices since the last call, oldest first (at most 64 are
    /// kept). Every row has `kind` (`enemy_sighted`, `order_dropped`,
    /// `order_failed`, `hint`: a party member's attack is wasted on its target, with
    /// `reason` as the ready line), `tick`, `hostile`, `observer`, `actor`, `action`
    /// (indices and ids, -1 where not applicable), `reason` and
    /// `encounter_start`.
    #[func]
    fn take_combat_notices(&mut self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(s) = self.stepper.as_mut() else {
            return out;
        };
        for n in s.take_combat_notices() {
            let mut d = VarDictionary::new();
            d.set("kind", &text(n.kind));
            d.set("tick", saturating_i64(n.tick));
            d.set("hostile", n.hostile);
            d.set("observer", n.observer);
            d.set("actor", n.actor);
            d.set("action", n.action);
            d.set("reason", &text(&n.reason));
            d.set("encounter_start", n.encounter_start);
            out.push(&d);
        }
        out
    }
}
