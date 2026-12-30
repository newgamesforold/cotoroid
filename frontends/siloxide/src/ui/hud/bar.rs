// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands on the action bar: the rules of `combat_bar.gd`.
//!
//! By itself the bar has the attack, the ways to attack and one slot for each line of powers. It stays as it is during a
//! fight. A character whose bar the player arranged keeps that arrangement, which is written to a file.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{AttackMode, CastRefusal};
use serde::{Deserialize, Serialize};

/// The slots of the bar, one for each digit.
pub const SLOTS: usize = 10;

const MODES: [(AttackMode, &str, &str); 6] = [
    (AttackMode::Flurry, "flurry", "Flurry"),
    (AttackMode::RapidShot, "rapid-shot", "Rapid Shot"),
    (AttackMode::PowerAttack, "power-attack", "Power Attack"),
    (
        AttackMode::CriticalStrike,
        "critical-strike",
        "Crit. Strike",
    ),
    (AttackMode::SniperShot, "sniper-shot", "Sniper Shot"),
    (AttackMode::PowerBlast, "power-blast", "Power Blast"),
];

/// Why what someone wears or holds does not let them use a power.
pub(crate) fn blocked_text(why: &CastRefusal) -> &'static str {
    match why {
        CastRefusal::MissingEquipment => "Needs a lightsaber",
        _ => "Can't be used in armour",
    }
}

/// What is written on the slot of a way to attack.
#[must_use]
pub fn mode_label(mode: AttackMode) -> &'static str {
    MODES
        .iter()
        .find(|(one, ..)| *one == mode)
        .map_or("Attack", |(_, _, label)| label)
}

/// What a slot does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deed {
    Attack,
    Mode(AttackMode),
    /// A line of powers, by its first one.
    Power(i32),
}

impl fmt::Display for Deed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Attack => f.write_str("attack"),
            Self::Mode(mode) => {
                let word = MODES.iter().find(|(one, ..)| one == mode);
                write!(f, "mode:{}", word.map_or("", |(_, word, _)| word))
            }
            Self::Power(line) => write!(f, "power:{line}"),
        }
    }
}

impl Deed {
    /// What is written in the file.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text == "attack" {
            return Some(Self::Attack);
        }
        if let Some(word) = text.strip_prefix("mode:") {
            let mode = MODES.iter().find(|(_, one, _)| *one == word)?;
            return Some(Self::Mode(mode.0));
        }
        Some(Self::Power(text.strip_prefix("power:")?.parse().ok()?))
    }
}

/// A way to attack that the leader knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    pub mode: AttackMode,
    /// The weapon in hand is right for it.
    pub fits: bool,
    pub icon: Option<String>,
}

/// A power that the leader knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Power {
    pub spell: i32,
    /// The first power of its line, and how many of the line come before it.
    pub line: i32,
    pub tier: u32,
    pub label: String,
    pub cost: i32,
    pub is_hostile: bool,
    pub is_affordable: bool,
    /// Why the leader's things prevent it.
    pub blocked: Option<&'static str>,
    pub icon: Option<String>,
}

impl Power {
    #[must_use]
    pub fn is_usable(&self) -> bool {
        self.is_affordable && self.blocked.is_none()
    }
}

/// Everything that the leader could put on the bar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    pub modes: Vec<Mode>,
    /// Without those that only conversations check for.
    pub powers: Vec<Power>,
    /// The powers that only conversations check for. They are never on the bar.
    pub talks: Vec<i32>,
    pub weapon: Option<String>,
}

impl Known {
    #[must_use]
    pub fn of(stepper: &Stepper) -> Self {
        let modes = stepper.attack_modes().into_iter().map(|one| Mode {
            mode: one.mode,
            fits: one.fits,
            icon: stepper.mode_icon_resref(one.mode),
        });
        let powers = stepper.leader_id().map(|leader| stepper.powers(leader));
        let (talks, powers): (Vec<_>, Vec<_>) = powers
            .into_iter()
            .flatten()
            .partition(|power| power.conversation);
        let powers = powers.into_iter().map(|power| Power {
            spell: power.spell,
            line: power.line,
            tier: power.tier,
            label: stepper.power_name(power.spell).unwrap_or(power.label),
            cost: power.cost,
            is_hostile: power.hostile,
            is_affordable: power.affordable,
            blocked: power.blocked.as_ref().map(blocked_text),
            icon: stepper.power_icon_resref(power.spell),
        });
        Self {
            modes: modes.collect(),
            powers: powers.collect(),
            talks: talks.into_iter().map(|power| power.spell).collect(),
            weapon: stepper.leader_weapon_icon_resref(),
        }
    }

    /// The powers by their lines, in the order in which the lines came, the weakest of each first.
    fn lines(&self) -> Vec<(i32, Vec<Power>)> {
        let mut lines: Vec<(i32, Vec<Power>)> = Vec::new();
        for power in &self.powers {
            match lines.iter_mut().find(|(line, _)| *line == power.line) {
                Some((_, line)) => line.push(power.clone()),
                None => lines.push((power.line, vec![power.clone()])),
            }
        }
        for (_, line) in &mut lines {
            line.sort_by_key(|power| (power.tier, power.spell));
        }
        lines
    }
}

/// The parts that the bar's editor has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Attack,
    Hostile,
    Support,
}

/// Something that is, or could be, on the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// `None` for an empty slot.
    pub deed: Option<Deed>,
    pub label: String,
    pub icon: Option<String>,
    pub is_hostile: bool,
    pub is_usable: bool,
    pub section: Section,
    /// The powers of its line, and which of them the slot casts.
    pub tiers: Vec<Power>,
    pub spell: Option<i32>,
}

impl Slot {
    fn empty() -> Self {
        Self {
            deed: None,
            label: String::new(),
            icon: None,
            is_hostile: false,
            is_usable: false,
            section: Section::Attack,
            tiers: Vec::new(),
            spell: None,
        }
    }

    /// The power that it casts.
    #[must_use]
    pub fn power(&self) -> Option<&Power> {
        self.tiers
            .iter()
            .find(|power| Some(power.spell) == self.spell)
    }
}

/// An arrangement of the player's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Own {
    /// What each slot does, or nothing.
    slots: Vec<String>,
    /// The powers that were there to choose from. One that is learned later takes the first free slot, once.
    seen: Vec<String>,
    /// What things were called, for those that are not known just now.
    labels: BTreeMap<String, String>,
}

impl Own {
    /// What was written to a file, unless it makes no sense.
    fn checked(mut self) -> Option<Self> {
        if self.slots.len() > SLOTS {
            return None;
        }
        self.slots.resize(SLOTS, String::new());
        let is_known = |text: &String| Deed::parse(text).is_some();
        for (place, text) in self.slots.iter().enumerate() {
            let is_double = self.slots[..place].contains(text);
            if !text.is_empty() && (!is_known(text) || is_double) {
                return None;
            }
        }
        self.seen.retain(is_known);
        Some(self)
    }
}

/// What the player has chosen for the bars, as it is in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Chosen {
    bars: BTreeMap<String, Own>,
    /// Which power of a line a slot casts, by character and line.
    powers: BTreeMap<String, i32>,
    /// Which of the quick things of a kind is used, by the kind and the body it is for.
    items: BTreeMap<String, String>,
}

/// The bar that came about by itself, and what was known then.
#[derive(Debug, Clone)]
struct Usual {
    known: Vec<String>,
    slots: Vec<Deed>,
}

/// The bars of all characters. A resource of the tree.
#[derive(Debug, Clone, Default)]
pub struct Bars {
    /// Where the player's choices are kept. They are forgotten without it.
    file: Option<PathBuf>,
    chosen: Chosen,
    usual: BTreeMap<String, Usual>,
}

impl Bars {
    /// The bars that the file has, if there is one.
    #[must_use]
    pub fn open(file: Option<PathBuf>) -> Self {
        let chosen = file.as_deref().and_then(read).unwrap_or_default();
        Self {
            file,
            chosen,
            usual: BTreeMap::new(),
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let text = serde_json::to_vec_pretty(&self.chosen).map_err(std::io::Error::from);
        if let Err(error) = text.and_then(|text| std::fs::write(file, text)) {
            log::warn!("could not keep the action bars: {error}");
        }
    }

    /// Whether the player arranged this character's bar.
    #[must_use]
    pub fn is_own(&self, who: &str) -> bool {
        self.chosen.bars.contains_key(who)
    }

    /// Everything that can be put on the bar.
    #[must_use]
    pub fn all(&self, who: &str, known: &Known) -> Vec<Slot> {
        let mut all = vec![Slot {
            deed: Some(Deed::Attack),
            label: "Attack".to_owned(),
            icon: known.weapon.clone(),
            is_hostile: true,
            is_usable: true,
            ..Slot::empty()
        }];
        all.extend(known.modes.iter().map(|mode| Slot {
            deed: Some(Deed::Mode(mode.mode)),
            label: mode_label(mode.mode).to_owned(),
            icon: mode.icon.clone(),
            is_hostile: true,
            is_usable: mode.fits,
            ..Slot::empty()
        }));
        for (line, tiers) in known.lines() {
            let wanted = self.chosen.powers.get(&choice(who, line));
            let power = tiers
                .iter()
                .find(|power| Some(&power.spell) == wanted)
                .or(tiers.last());
            let Some(power) = power.cloned() else {
                continue;
            };
            all.push(Slot {
                deed: Some(Deed::Power(line)),
                is_usable: power.is_usable(),
                label: power.label,
                icon: power.icon,
                is_hostile: power.is_hostile,
                section: if power.is_hostile {
                    Section::Hostile
                } else {
                    Section::Support
                },
                spell: Some(power.spell),
                tiers,
            });
        }
        all
    }

    /// The bar of a character: as many slots as are in use, or all of them.
    pub fn slots(&mut self, who: &str, known: &Known, in_fight: bool, all: bool) -> Vec<Slot> {
        let there = self.all(who, known);
        let mut slots = if self.is_own(who) {
            self.own_slots(who, known, &there, in_fight)
        } else {
            self.usual_slots(who, &there, in_fight)
        };
        if all {
            slots.resize_with(SLOTS, Slot::empty);
        } else {
            let used = slots.iter().rposition(|slot| slot.deed.is_some());
            slots.truncate(used.map_or(0, |last| last + 1));
        }
        slots
    }

    fn usual_slots(&mut self, who: &str, there: &[Slot], in_fight: bool) -> Vec<Slot> {
        // Only what there is counts here, not whether it can be used now.
        let known: Vec<String> = there
            .iter()
            .map(|slot| slot.deed.map(|deed| deed.to_string()).unwrap_or_default())
            .collect();
        let is_right = self
            .usual
            .get(who)
            .is_some_and(|usual| in_fight || usual.known == known);
        if !is_right {
            let slots = there.iter().filter_map(|slot| slot.deed).take(SLOTS);
            let slots = slots.collect();
            self.usual.insert(who.to_owned(), Usual { known, slots });
        }
        let slots = self.usual.get(who).map(|usual| usual.slots.as_slice());
        slots
            .unwrap_or_default()
            .iter()
            .map(|deed| known_or_gone(there, *deed, ""))
            .collect()
    }

    fn own_slots(&mut self, who: &str, known: &Known, there: &[Slot], in_fight: bool) -> Vec<Slot> {
        let Some(own) = self.chosen.bars.get_mut(who) else {
            return Vec::new();
        };
        let before = own.clone();
        // A slot may have been given a later power of a line before there were lines.
        for place in 0..own.slots.len() {
            let Some(Deed::Power(spell)) = Deed::parse(&own.slots[place]) else {
                continue;
            };
            // Nor were the powers for conversations left out.
            if known.talks.contains(&spell) {
                own.slots[place].clear();
                continue;
            }
            let Some(power) = known.powers.iter().find(|power| power.spell == spell) else {
                continue;
            };
            let line = Deed::Power(power.line).to_string();
            if line != own.slots[place] {
                let is_there = own.slots.contains(&line);
                own.slots[place] = if is_there { String::new() } else { line };
            }
        }
        if !in_fight {
            for power in &known.powers {
                let line = Deed::Power(power.line).to_string();
                if own.seen.contains(&line) {
                    continue;
                }
                own.seen.push(line.clone());
                if !own.slots.contains(&line)
                    && let Some(free) = own.slots.iter_mut().find(|slot| slot.is_empty())
                {
                    *free = line;
                }
            }
        }
        for slot in there {
            let Some(text) = slot.deed.map(|deed| deed.to_string()) else {
                continue;
            };
            if own.slots.contains(&text) && own.labels.get(&text) != Some(&slot.label) {
                own.labels.insert(text, slot.label.clone());
            }
        }
        let slots = own.slots.iter().map(|text| match Deed::parse(text) {
            Some(deed) => {
                known_or_gone(there, deed, own.labels.get(text).map_or("", String::as_str))
            }
            None => Slot::empty(),
        });
        let slots = slots.collect();
        if *own != before {
            self.save();
        }
        slots
    }

    /// The player's own arrangement, which begins as what is on the bar now.
    fn begin(&mut self, who: &str, known: &Known, in_fight: bool) -> &mut Own {
        if !self.is_own(who) {
            let text = |slot: &Slot| slot.deed.map(|deed| deed.to_string()).unwrap_or_default();
            let slots = self.slots(who, known, in_fight, true);
            let mut own = Own {
                slots: slots.iter().map(text).collect(),
                ..Own::default()
            };
            for (line, _) in known.lines() {
                own.seen.push(Deed::Power(line).to_string());
            }
            for slot in self.all(who, known) {
                own.labels.insert(text(&slot), slot.label);
            }
            self.chosen.bars.insert(who.to_owned(), own);
        }
        self.chosen.bars.entry(who.to_owned()).or_default()
    }

    /// Put something into a slot. It is taken away from where it was.
    pub fn assign(&mut self, who: &str, known: &Known, in_fight: bool, slot: usize, deed: Deed) {
        let own = self.begin(who, known, in_fight);
        let text = deed.to_string();
        for one in own.slots.iter_mut().filter(|one| **one == text) {
            one.clear();
        }
        if let Some(slot) = own.slots.get_mut(slot) {
            *slot = text;
        }
        self.save();
    }

    pub fn swap(&mut self, who: &str, known: &Known, in_fight: bool, one: usize, other: usize) {
        let own = self.begin(who, known, in_fight);
        if one.max(other) < own.slots.len() {
            own.slots.swap(one, other);
        }
        self.save();
    }

    pub fn clear(&mut self, who: &str, known: &Known, in_fight: bool, slot: usize) {
        let own = self.begin(who, known, in_fight);
        if let Some(slot) = own.slots.get_mut(slot) {
            slot.clear();
        }
        self.save();
    }

    /// Go back to the bar that comes about by itself.
    pub fn reset(&mut self, who: &str) {
        self.chosen.bars.remove(who);
        self.usual.remove(who);
        self.save();
    }

    /// Have a slot cast another power of its line.
    pub fn choose_power(&mut self, who: &str, line: i32, spell: i32) {
        self.chosen.powers.insert(choice(who, line), spell);
        self.save();
    }

    /// The thing that the player chose for a kind of quick things.
    #[must_use]
    pub fn chosen_item(&self, kind: &str) -> Option<&str> {
        self.chosen.items.get(kind).map(String::as_str)
    }

    pub fn choose_item(&mut self, kind: &str, item: &str) {
        self.chosen.items.insert(kind.to_owned(), item.to_owned());
        self.save();
    }
}

fn choice(who: &str, line: i32) -> String {
    format!("{who}/{line}")
}

fn read(file: &Path) -> Option<Chosen> {
    let text = std::fs::read(file).ok()?;
    let mut chosen: Chosen = match serde_json::from_slice(&text) {
        Ok(chosen) => chosen,
        Err(error) => {
            log::warn!("the action bars of {} are lost: {error}", file.display());
            return None;
        }
    };
    let bars = std::mem::take(&mut chosen.bars).into_iter();
    chosen.bars = bars
        .filter_map(|(who, own)| Some((who, own.checked()?)))
        .collect();
    Some(chosen)
}

/// Something on the bar, which cannot be used while the character does not have it.
fn known_or_gone(there: &[Slot], deed: Deed, label: &str) -> Slot {
    if let Some(slot) = there.iter().find(|slot| slot.deed == Some(deed)) {
        return slot.clone();
    }
    let label = match deed {
        _ if !label.is_empty() => label,
        Deed::Attack => "Attack",
        Deed::Mode(mode) => mode_label(mode),
        Deed::Power(_) => "Power",
    };
    Slot {
        deed: Some(deed),
        label: label.to_owned(),
        is_hostile: true,
        ..Slot::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power(spell: i32, line: i32, tier: u32, is_hostile: bool) -> Power {
        Power {
            spell,
            line,
            tier,
            label: format!("Power {spell}"),
            cost: 10,
            is_hostile,
            is_affordable: true,
            blocked: None,
            icon: None,
        }
    }

    fn known(powers: Vec<Power>) -> Known {
        let mode = |mode, fits| Mode {
            mode,
            fits,
            icon: None,
        };
        Known {
            modes: vec![
                mode(AttackMode::Flurry, true),
                mode(AttackMode::RapidShot, false),
            ],
            powers,
            talks: Vec::new(),
            weapon: None,
        }
    }

    fn deeds(slots: &[Slot]) -> Vec<String> {
        slots
            .iter()
            .map(|slot| slot.deed.map(|deed| deed.to_string()).unwrap_or_default())
            .collect()
    }

    #[test]
    fn a_line_of_powers_has_one_slot_that_casts_the_strongest_or_the_chosen_one() {
        let known = known(vec![power(7, 5, 1, true), power(5, 5, 0, true)]);
        let mut bars = Bars::default();
        let slots = bars.slots("player", &known, false, false);
        assert_eq!(
            deeds(&slots),
            ["attack", "mode:flurry", "mode:rapid-shot", "power:5"]
        );
        assert_eq!(slots[3].spell, Some(7));
        assert!(slots[1].is_usable && !slots[2].is_usable);
        bars.choose_power("player", 5, 5);
        let slots = bars.slots("player", &known, false, false);
        assert_eq!(slots[3].spell, Some(5));
        assert_eq!(slots[3].tiers.len(), 2);
        // Someone else has not chosen anything.
        assert_eq!(bars.slots("carth", &known, false, false)[3].spell, Some(7));
    }

    #[test]
    fn nothing_moves_on_the_bar_during_a_fight() {
        let mut bars = Bars::default();
        let first = known(vec![power(5, 5, 0, true)]);
        let later = known(vec![power(3, 3, 0, false), power(5, 5, 0, true)]);
        let before = deeds(&bars.slots("player", &first, false, false));
        assert_eq!(deeds(&bars.slots("player", &later, true, false)), before);
        let after = deeds(&bars.slots("player", &later, false, false));
        assert_eq!(after[3..], ["power:3", "power:5"]);
    }

    #[test]
    fn an_arrangement_of_ones_own_is_kept_and_new_powers_fill_a_free_slot_once() {
        let folder = std::env::temp_dir().join(format!("cotoroid-bars-{}", std::process::id()));
        let file = Some(folder.with_extension("json"));
        let mut bars = Bars::open(file.clone());
        let first = known(vec![power(5, 5, 0, true)]);
        bars.assign("player", &first, false, 9, Deed::Attack);
        bars.swap("player", &first, false, 1, 3);
        bars.clear("player", &first, false, 2);
        let expected = [
            "",
            "power:5",
            "",
            "mode:flurry",
            "",
            "",
            "",
            "",
            "",
            "attack",
        ];
        assert_eq!(deeds(&bars.slots("player", &first, false, false)), expected);

        let mut bars = Bars::open(file.clone());
        let later = known(vec![power(5, 5, 0, true), power(3, 3, 0, false)]);
        assert_eq!(deeds(&bars.slots("player", &later, true, false)), expected);
        let slots = deeds(&bars.slots("player", &later, false, false));
        assert_eq!(slots[0], "power:3");
        bars.clear("player", &later, false, 0);
        let slots = deeds(&bars.slots("player", &later, false, false));
        assert_eq!(slots[0], "", "a power that was taken away comes back");

        // What is no longer known stays where it is, with its name.
        let slots = bars.slots("player", &known(Vec::new()), false, false);
        assert_eq!(slots[1].label, "Power 5");
        assert!(!slots[1].is_usable);
        bars.reset("player");
        assert!(!Bars::open(file.clone()).is_own("player"));
        if let Some(file) = file {
            _ = std::fs::remove_file(file);
        }
    }

    #[test]
    fn a_power_for_conversations_leaves_the_bar_that_had_it() {
        let mut bars = Bars::default();
        let before = known(vec![power(6, 6, 0, false), power(5, 5, 0, true)]);
        bars.assign("player", &before, false, 0, Deed::Power(6));
        assert_eq!(
            deeds(&bars.slots("player", &before, false, false))[0],
            "power:6"
        );
        let now = Known {
            talks: vec![6],
            ..known(vec![power(5, 5, 0, true)])
        };
        let slots = deeds(&bars.slots("player", &now, false, false));
        assert!(slots[0].is_empty() && !slots.contains(&"power:6".to_owned()));
        assert!(slots.contains(&"power:5".to_owned()));
    }

    #[test]
    fn a_file_that_makes_no_sense_is_not_used() {
        let own = |slots: &[&str]| Own {
            slots: slots.iter().map(|slot| (*slot).to_owned()).collect(),
            ..Own::default()
        };
        assert!(own(&["attack", "", "power:3"]).checked().is_some());
        assert!(own(&["attack", "attack"]).checked().is_none());
        assert!(own(&["dance"]).checked().is_none());
        assert!(own(&[""; 11]).checked().is_none());
    }
}
