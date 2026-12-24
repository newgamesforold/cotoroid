// SPDX-License-Identifier: GPL-3.0-or-later

//! The player-action calls of `CotoroidWorld` (protocol v11, ADR-0030):
//! the inventory panel's Use button, the leader's power list and the
//! Security and Bash choices of a locked object read these and send the
//! commands. Glue only: the stepper holds the logic (`stepper/actions.rs`)
//! and the core validates every command and says which actions an object
//! offers.

use cotoroid_protocol::{AttackMode, ItemId, ObjectAction};
use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::stepper::OffHandState;

fn command_id<E>(r: Result<cotoroid_protocol::CommandId, E>) -> i64 {
    r.map_or(-1, |id| saturating_i64(id.0))
}

/// A target argument: below 0 is "the leader itself".
fn target_of(index: i64) -> Option<usize> {
    usize::try_from(index).ok()
}

fn action_of(word: &str) -> Option<ObjectAction> {
    match word {
        "security" => Some(ObjectAction::Security),
        "bash" => Some(ObjectAction::Bash),
        _ => None,
    }
}

/// The word of an attack mode: what `attack_modes` rows carry and
/// `mode_attack` takes.
pub(super) fn mode_word(mode: AttackMode) -> &'static str {
    match mode {
        AttackMode::RapidShot => "rapid-shot",
        AttackMode::PowerAttack => "power-attack",
        AttackMode::CriticalStrike => "critical-strike",
        AttackMode::SniperShot => "sniper-shot",
        AttackMode::PowerBlast => "power-blast",
        _ => "flurry",
    }
}

pub(super) fn mode_of(word: &str) -> Option<AttackMode> {
    AttackMode::ALL.into_iter().find(|m| mode_word(*m) == word)
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Whether using the pack item `item` needs a target the player picks
    /// (its power is cast against an enemy).
    #[func]
    fn item_needs_target(&self, item: i64) -> bool {
        let (Some(s), Ok(item)) = (self.stepper.as_ref(), u32::try_from(item)) else {
            return false;
        };
        s.item_needs_target(ItemId(item))
    }

    /// Queues `UseItem` of the leader: `target` is an entity index, or
    /// below 0 for the leader itself. Returns the command's id, or -1.
    /// The core decides (possession, range, the power).
    #[func]
    fn use_item(&mut self, item: i64, target: i64) -> i64 {
        let (Some(s), Ok(item)) = (self.stepper.as_mut(), u32::try_from(item)) else {
            return -1;
        };
        command_id(s.use_item(ItemId(item), target_of(target)))
    }

    /// How command `id` (the number `use_item` and `cast_power` return) went:
    /// `accepted`, `rejected`, `superseded`, or `pending` until its tick has run.
    /// An unknown id (or -1) is `pending` too; callers drop an id that stays so.
    #[func]
    fn command_outcome(&self, id: i64) -> GString {
        let word = match (self.stepper.as_ref(), u64::try_from(id)) {
            (Some(s), Ok(id)) => s.outcome_word(cotoroid_protocol::CommandId(id)),
            _ => "pending",
        };
        GString::from(word)
    }

    /// The picture of power `spell`; empty when it has none.
    #[func]
    fn power_icon(&self, spell: i64) -> GString {
        let resref = i32::try_from(spell)
            .ok()
            .and_then(|i| self.stepper.as_ref()?.power_icon_resref(i));
        self.icon_file_path(resref.as_deref())
    }

    /// The picture of the weapon the leader holds, for the Attack slot; empty
    /// when unarmed or without a picture.
    #[func]
    fn leader_weapon_icon(&self) -> GString {
        self.icon_file_path(
            self.stepper
                .as_ref()
                .and_then(|s| s.leader_weapon_icon_resref())
                .as_deref(),
        )
    }

    /// The leader's powers as rows: `spell`, `label` (the power's name in the
    /// talk table, else its table label), `cost`, `range_mm`
    /// (-1 for no limit), `hostile`, `affordable`, `blocked` (`""`, `"armour"` when worn armour forbids the
    /// power, `"saber"` when it needs a held lightsaber; ADR-0028 amendment 9),
    /// `line` and `tier` (ADR-0047 amendment 8).
    #[func]
    fn leader_powers(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref()
            && let Some(leader) = s.leader()
        {
            for p in &s.powers(leader) {
                let mut d = VarDictionary::new();
                d.set("spell", i64::from(p.spell));
                let name = s.power_name(p.spell).unwrap_or_else(|| p.label.clone());
                d.set("label", &GString::from(name.as_str()).to_variant());
                d.set("cost", i64::from(p.cost));
                d.set("range_mm", p.range_mm.unwrap_or(-1));
                d.set("hostile", p.hostile);
                d.set("affordable", p.affordable);
                d.set(
                    "blocked",
                    &GString::from(match p.blocked {
                        Some(cotoroid_protocol::CastRefusal::ForbiddenEquipment) => "armour",
                        Some(cotoroid_protocol::CastRefusal::MissingEquipment) => "saber",
                        _ => "",
                    })
                    .to_variant(),
                );
                d.set("line", i64::from(p.line));
                d.set("tier", i64::from(p.tier));
                d.set(
                    "icon",
                    &self.icon_file_path(s.power_icon_resref(p.spell).as_deref()),
                );
                out.push(&d);
            }
        }
        out
    }

    /// The leader's current and maximum Force points, as `[current, max]`
    /// (the HUD line of the power list).
    #[func]
    fn leader_force_points(&self) -> PackedInt32Array {
        let mut out = PackedInt32Array::new();
        if let Some(s) = self.stepper.as_ref()
            && let Some(p) = s.leader_force_points()
        {
            out.push(p.0);
            out.push(p.1);
        }
        out
    }

    /// Queues `CastPower` of the leader at entity `target` (below 0: the
    /// leader itself). Returns the command's id, or -1.
    #[func]
    fn cast_power(&mut self, power: i64, target: i64) -> i64 {
        let (Some(s), Ok(power)) = (self.stepper.as_mut(), i32::try_from(power)) else {
            return -1;
        };
        command_id(s.cast_power(power, target_of(target)))
    }

    /// Queues `UseSkill` of the leader (protocol v28): `target` is an entity
    /// index, or below 0 for the leader itself. Returns the command's id, or -1.
    #[func]
    fn use_skill(&mut self, skill: i64, target: i64) -> i64 {
        let (Some(s), Ok(skill)) = (self.stepper.as_mut(), i32::try_from(skill)) else {
            return -1;
        };
        command_id(s.use_skill(skill, target_of(target)))
    }

    /// Queues `ModeAttack` of the leader on entity `target` with the attack
    /// mode `mode` (`flurry`, `rapid-shot`, `power-attack`, `critical-strike`,
    /// `sniper-shot` or `power-blast`, as `attack_modes` names them). Returns
    /// the command's id, or -1.
    #[func]
    fn mode_attack(&mut self, mode: GString, target: i64) -> i64 {
        let (Some(s), Some(mode), Ok(target)) = (
            self.stepper.as_mut(),
            mode_of(&mode.to_string()),
            usize::try_from(target),
        ) else {
            return -1;
        };
        command_id(s.mode_attack(mode, target))
    }

    /// The attack modes the leader has a rank in, as rows `mode` (the word
    /// `mode_attack` takes), `rank` (1 to 3), `fits` (the weapon in hand is of
    /// the mode's kind), `melee`/`ranged` and `feat` (the rank's row in
    /// `feats.2da`, for `feat_description`). The core decides; the menu
    /// over a hostile target offers the rows that fit.
    #[func]
    fn attack_modes(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref() {
            for m in s.attack_modes() {
                let mut d = VarDictionary::new();
                d.set("mode", &GString::from(mode_word(m.mode)).to_variant());
                d.set("rank", i64::from(m.rank));
                d.set("fits", m.fits);
                d.set("ranged", m.mode.ranged());
                d.set("feat", i64::from(m.feat));
                d.set(
                    "icon",
                    &self.icon_file_path(s.mode_icon_resref(m.mode).as_deref()),
                );
                out.push(&d);
            }
        }
        out
    }

    /// Whether entity `entity_index` is a living creature the core's
    /// affordances make `Attack` the default action on (where the attack-mode
    /// menu is offered).
    #[func]
    fn is_attackable(&self, entity_index: i64) -> bool {
        let (Some(s), Ok(index)) = (self.stepper.as_ref(), usize::try_from(entity_index)) else {
            return false;
        };
        s.is_attackable(index)
    }

    /// What the leader's left hand holds: `item` (an equipped item, in
    /// `equipment_items` as slot 5), `double` (the other end of the
    /// double weapon in the right hand) or `empty`.
    #[func]
    fn leader_off_hand(&self) -> GString {
        let state = self
            .stepper
            .as_ref()
            .map_or(OffHandState::Empty, |s| s.leader_off_hand());
        GString::from(match state {
            OffHandState::Item => "item",
            OffHandState::DoubleWeapon => "double",
            OffHandState::Empty => "empty",
        })
    }

    /// Schedules a `ModeAttack` at core tick `tick` (`--mode-attack` words).
    #[func]
    fn schedule_mode_attack(&mut self, tick: i64, actor: i64, target: i64, mode: GString) -> i64 {
        let (Some(s), Ok(tick), Ok(actor), Ok(target), Some(mode)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(actor),
            usize::try_from(target),
            mode_of(&mode.to_string()),
        ) else {
            return -1;
        };
        command_id(s.schedule_mode_attack(tick, actor, target, mode))
    }

    /// Schedules a `UseSkill` at core tick `tick` (`--use-skill` words);
    /// `item` below 0 leaves the item to the core.
    #[func]
    fn schedule_use_skill(
        &mut self,
        tick: i64,
        actor: i64,
        skill: i64,
        target: i64,
        item: i64,
    ) -> i64 {
        let (Some(s), Ok(tick), Ok(actor), Ok(skill), Ok(target)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(actor),
            i32::try_from(skill),
            usize::try_from(target),
        ) else {
            return -1;
        };
        let item = u32::try_from(item).ok().map(ItemId);
        command_id(s.schedule_use_skill(tick, actor, skill, target, item))
    }

    /// The extra actions the core offers for entity `entity_index`, as rows
    /// `action` (`security`, `bash` or `mine`) and `available` (its command
    /// would be accepted now). A `mine` row (KotOR II) also has `item` and
    /// `name` of the mine and `opens`: its blast would open this lock. Empty
    /// unless the object is locked.
    #[func]
    fn object_actions(&self, entity_index: i64) -> Array<VarDictionary> {
        let mut out = Array::new();
        let (Some(s), Ok(index)) = (self.stepper.as_ref(), usize::try_from(entity_index)) else {
            return out;
        };
        for a in s.object_actions(index) {
            let mut d = VarDictionary::new();
            let name = match a.action {
                ObjectAction::Bash => "bash",
                ObjectAction::AttachMine { item, opens } => {
                    d.set("item", i64::from(item.0));
                    let name = s.mine_name(item);
                    d.set("name", &GString::from(name.as_str()).to_variant());
                    d.set("opens", opens);
                    "mine"
                }
                _ => "security",
            };
            d.set("action", &GString::from(name).to_variant());
            d.set("available", a.unavailable.is_none());
            out.push(&d);
        }
        out
    }

    /// Queues `Security` or `Bash` (`action` is `"security"` or `"bash"`)
    /// of the leader on entity `entity_index`. Returns the command's id, or
    /// -1.
    #[func]
    fn lock_action(&mut self, action: GString, entity_index: i64) -> i64 {
        let (Some(s), Some(action), Ok(index)) = (
            self.stepper.as_mut(),
            action_of(&action.to_string()),
            usize::try_from(entity_index),
        ) else {
            return -1;
        };
        command_id(s.lock_action(action, index))
    }

    /// Queues `AttachMine` of the leader: the mine `item` on the lock of
    /// entity `entity_index`. Returns the command's id, or -1.
    #[func]
    fn attach_mine(&mut self, item: i64, entity_index: i64) -> i64 {
        let (Some(s), Ok(item), Ok(index)) = (
            self.stepper.as_mut(),
            u32::try_from(item),
            usize::try_from(entity_index),
        ) else {
            return -1;
        };
        let action = ObjectAction::AttachMine {
            item: ItemId(item),
            opens: false,
        };
        command_id(s.lock_action(action, index))
    }

    /// **Test-only.** Locks the door or container at `entity_index` before a
    /// run (`--lock` of the CLI). Returns whether it could be locked.
    #[func]
    fn lock_object(&mut self, entity_index: i64) -> bool {
        let (Some(s), Ok(index)) = (self.stepper.as_mut(), usize::try_from(entity_index)) else {
            return false;
        };
        s.lock_object(index)
    }

    /// Schedules a `UseItem` at core tick `tick` (verification scripts; the
    /// `use-item words` of `cotoroid-cli module run --use-item`). Returns
    /// the command's id, or -1.
    #[func]
    fn schedule_use_item(&mut self, tick: i64, actor: i64, item: i64, target: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(actor), Ok(item), Ok(target)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(actor),
            u32::try_from(item),
            usize::try_from(target),
        ) else {
            return -1;
        };
        command_id(s.schedule_use_item(tick, actor, ItemId(item), target))
    }

    /// Schedules a `CastPower` at core tick `tick` (`--cast` words).
    #[func]
    fn schedule_cast(&mut self, tick: i64, actor: i64, power: i64, target: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(actor), Ok(power), Ok(target)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(actor),
            i32::try_from(power),
            usize::try_from(target),
        ) else {
            return -1;
        };
        command_id(s.schedule_cast(tick, actor, power, target))
    }

    /// Schedules a `Security` (`bash` false) or `Bash` of the leader on
    /// entity `entity_index` (`--security` and `--bash` words).
    #[func]
    fn schedule_lock_action(
        &mut self,
        tick: i64,
        entity_index: i64,
        bash: bool,
        append: bool,
    ) -> i64 {
        let (Some(s), Ok(tick), Ok(index)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(entity_index),
        ) else {
            return -1;
        };
        let action = if bash {
            ObjectAction::Bash
        } else {
            ObjectAction::Security
        };
        command_id(s.schedule_lock_action(tick, action, index, append))
    }
}

/// Applies the Force and skill options of the player (`--pc-power`,
/// `--pc-force-points`, `--pc-skill` of `cotoroid-cli module run`) to a
/// spec, as the CLI does, so the same options give the same run header and
/// the same hash.
///
/// # Errors
///
/// A value that is not a number (or `ROW:RANKS`), with the option named.
pub(super) fn with_force_and_skills(
    spec: cotoroid_core::PlayerSpec,
    powers: &[String],
    points: &str,
    skills: &[String],
) -> Result<cotoroid_core::PlayerSpec, crate::session::SessionError> {
    let bad = |what: &str, text: &str| crate::session::SessionError(format!("bad {what} `{text}`"));
    let mut rows = Vec::new();
    for p in powers.iter().filter(|p| !p.trim().is_empty()) {
        rows.push(p.trim().parse::<i32>().map_err(|_| bad("--pc-power", p))?);
    }
    let points = match points.trim() {
        "" => 0,
        t => t.parse::<i32>().map_err(|_| bad("--pc-force-points", t))?,
    };
    let mut spec = spec.with_force(rows, points);
    for s in skills.iter().filter(|s| !s.trim().is_empty()) {
        let parsed = s.split_once(':').and_then(|(r, n)| {
            Some((r.trim().parse::<i32>().ok()?, n.trim().parse::<i32>().ok()?))
        });
        spec.skills
            .push(parsed.ok_or_else(|| bad("--pc-skill", s))?);
    }
    Ok(spec)
}
