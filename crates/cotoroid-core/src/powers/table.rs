// SPDX-License-Identifier: GPL-3.0-or-later

//! What `spells.2da` says about a Force power (ADR-0028 decisions 1 to 3),
//! read through the rules handle: the cost, the range, the conjuration,
//! cast and catch times, the impact script, the clips of the sequence and
//! whether the power is hostile.
//!
//! Column names are the profile's (checked against both local tables):
//! `forcepoints`, `range`, `impactscript`, `conjtime`, `casttime`,
//! `catchtime`, `conjanim`, `catchanim`, `hostilesetting`. A blank or
//! unreadable cell is
//! 0 (times, cost), "no limit" (range), "none" (script) or "not hostile".
//! Nothing here names a power, a script or a row of the game.

use std::collections::BTreeSet;

use cotoroid_rules::cell::parse_int;
use cotoroid_rules::{RulesTables, SpellId};

use crate::alignment::PowerSide;

/// The reach of `T` (touch), millimetres (`ranges.2da` row 1;
/// the same row serves `P` aimed at another creature).
pub const TOUCH_MM: i64 = 2_250;

/// **Provisional** reach of the `range` letters, in millimetres:
/// KotOR.js `TalentSpell.getCastRange` (`S` 10 m, `M` 15 m, `L` 28 m, `W`
/// 15 m), and touch at 2.25 m (the value KotOR.js keeps in a comment, the
/// touch row of the NWN `ranges.2da`). A blank cell and an unknown letter have
/// no limit: the cast starts where the caster stands. `P` (personal) has none
/// aimed at the caster and is touch plus personal space aimed at another
/// creature (`World::personal_range_mm`).
pub const RANGES_MM: &[(&str, i64)] = &[
    ("T", TOUCH_MM),
    ("S", 10_000),
    ("M", 15_000),
    ("W", 15_000),
    ("L", 28_000),
];

/// The clips of a cast's sequence for one `conjanim` family: the conjuration one-shot, and the loop that holds the pose until
/// the power takes effect (`None`: the family has no loop, the creature
/// returns to its ready or idle pose when the one-shot ends). Presentation
/// only: the cast's timing comes from the table's times, never from the
/// animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipFamily {
    /// The one-shot that starts the cast.
    pub conjure: &'static str,
    /// The loop that follows it until the effect.
    pub hold: Option<&'static str>,
}

/// The families by the `conjanim` cell (KotOR.js
/// `TalentSpell.getConjureAnimation` and `getCastingAnimation`, without
/// their two row exceptions): `up` is `castout3` and `castoutlp3`,
/// `throw` is `throwgren` (a grenade: KotOR.js gives it no loop). Compared
/// without case.
pub const CLIP_FAMILIES: &[(&str, ClipFamily)] = &[
    (
        "up",
        ClipFamily {
            conjure: "castout3",
            hold: Some("castoutlp3"),
        },
    ),
    (
        "throw",
        ClipFamily {
            conjure: "throwgren",
            hold: None,
        },
    ),
];

/// The family of a `conjanim` cell that is not in [`CLIP_FAMILIES`] (`hand`,
/// `dark`, blank, anything else): `castout1` and `castoutlp1`.
pub const DEFAULT_CLIP_FAMILY: ClipFamily = ClipFamily {
    conjure: "castout1",
    hold: Some("castoutlp1"),
};

/// The conjuration animation of a `conjanim` cell that is not in
/// [`CLIP_FAMILIES`].
pub const DEFAULT_CONJURE_ANIMATION: &str = DEFAULT_CLIP_FAMILY.conjure;

/// **Provisional.** The equipment bit of a required lightsaber ("equipment bitmask 64"). The only bit read: the meaning of the
/// others is unknown.
pub const REQUIRE_LIGHTSABER: i32 = 64;

/// The `conjanim` cell whose power is thrown (the family that has a catch
/// variant, [`CATCH_THROW_FAMILY`]).
pub const THROW_CONJANIM: &str = "throw";

/// The clip a `catchanim` cell names, for the moment the caster takes the
/// thrown thing back. A blank cell has no catch. Compared without
/// case.
pub const CATCH_CLIPS: &[(&str, &str)] = &[("catch", "catchsab")];

/// The family of a thrown power whose row has a `catchanim`: the
/// thrown thing comes back, so it is a saber throw (`throwsab`, held by
/// `throwsablp`, caught by its [`CATCH_CLIPS`] clip). KotOR.js picks these
/// two clips by two row numbers; here the table's own `catchanim` tells a
/// thrown saber from a thrown grenade, which has none.
pub const CATCH_THROW_FAMILY: ClipFamily = ClipFamily {
    conjure: "throwsab",
    hold: Some("throwsablp"),
};

/// The clips of the cast of a row with these `conjanim` and `catchanim` cells
/// (see [`CLIP_FAMILIES`] and [`CATCH_THROW_FAMILY`]): the family and the
/// catch clip, if any.
#[must_use]
pub fn clips_of(conjanim: &str, catchanim: &str) -> (ClipFamily, Option<&'static str>) {
    let catch = CATCH_CLIPS
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(catchanim))
        .map(|(_, v)| *v);
    if catch.is_some() && conjanim.eq_ignore_ascii_case(THROW_CONJANIM) {
        return (CATCH_THROW_FAMILY, catch);
    }
    let family = CLIP_FAMILIES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(conjanim))
        .map_or(DEFAULT_CLIP_FAMILY, |(_, v)| *v);
    (family, catch)
}

/// Milliseconds of a `spells.2da` time cell to ticks (60 per second),
/// rounded half to even: integer arithmetic, so no float enters the
/// simulation (ADR-0006). Negative values are 0.
#[must_use]
pub fn ms_to_ticks(ms: i64) -> u64 {
    let ms = u64::try_from(ms.max(0)).unwrap_or(0);
    // ticks = ms * 60 / 1000 = ms * 3 / 50.
    let num = ms.saturating_mul(3);
    let (q, r) = (num / 50, num % 50);
    match r.cmp(&25) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q & 1),
    }
}

/// The `exclusion` bit of a power that is not for the living.
pub const EXCLUDES_LIVING: i32 = 1;
/// The `exclusion` bit of a power that is not for droids.
pub const EXCLUDES_DROIDS: i32 = 2;

/// One Force power as the cast action needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerRow {
    /// The row.
    pub spell: i32,
    /// `forcepoints`: the cost (0 when blank; never negative).
    pub cost: i32,
    /// The reach of `range` (`None`: no limit).
    pub range_mm: Option<i64>,
    /// `conjtime` in ticks.
    pub conjure_ticks: u64,
    /// `casttime` in ticks.
    pub cast_ticks: u64,
    /// `catchtime` in ticks.
    pub catch_ticks: u64,
    /// `impactscript`, lowercase (`None` when blank).
    pub impact_script: Option<String>,
    /// The conjuration animation ([`CLIP_FAMILIES`]).
    pub conjure_animation: &'static str,
    /// The loop that holds the pose until the effect (`None`: the
    /// family has none).
    pub hold_animation: Option<&'static str>,
    /// The clip of the catch, during `catchtime` (`None`: the row
    /// has no `catchanim`).
    pub catch_animation: Option<&'static str>,
    /// `hostilesetting` is 1: the power is cast against an enemy.
    pub hostile: bool,
    /// `goodevil`: the side the power is on (`G` light, `E` dark). The cost above is the table's; [`World::power_for`] gives the
    /// caster's.
    pub side: PowerSide,
    /// The equipment the caster must hold: a
    /// mask of [`REQUIRE_LIGHTSABER`]; 0 for none. Read from a
    /// `requireitemmask` cell when the table has one, else [`REQUIRE_LIGHTSABER`]
    /// for a saber throw (the row with a catch clip).
    pub require_mask: i32,
    /// The equipment bits that forbid the power: it is
    /// refused while the caster's [`World::equipment_bits`] overlap this
    /// mask. Read from the `forbiditemmask` cell (0 when blank).
    pub forbid_mask: i32,
    /// The kinds of creature the player's menu does not offer the power on
    /// (`exclusion`): [`EXCLUDES_LIVING`] and
    /// [`EXCLUDES_DROIDS`]; 0 for none.
    pub exclusion: i32,
    /// (ADR-0028 amendments 8 and 10) The power is for its user: `range` is
    /// `P` (personal), or `itemtargeting` is 1 on a non-hostile row (an item
    /// used on oneself: the energy shields, disguises; a hostile plot row
    /// with the mark is aimed at its target). A player command aimed
    /// elsewhere is refused and the party tactician never offers it to
    /// another member; a script's cast lands on whatever it aimed at.
    pub self_only: bool,
    /// `range` is `P`: aimed at the caster the power has no
    /// reach; aimed at another creature it resolves as touch ([`TOUCH_MM`])
    /// plus each creature's personal space less 0.5 m
    /// (`World::personal_range_mm`).
    pub personal_range: bool,
    /// (KotOR II) The `formmask` cell: the Force and lightsaber forms
    /// the power belongs to, as bits ([`crate::powers::forms::FORM_MASK_BITS`]);
    /// 0 when blank or absent (KotOR I has no such column).
    pub form_mask: i32,
}

fn cell<'a>(row: &'a cotoroid_rules::SpellRow, column: &str) -> Option<&'a str> {
    row.extra
        .get(column)
        .and_then(|c| c.as_deref())
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != "****")
}

fn cell_int(row: &cotoroid_rules::SpellRow, column: &str) -> i64 {
    cell(row, column).and_then(parse_int).unwrap_or(0)
}

/// The reach of a `range` letter (see [`RANGES_MM`]).
#[must_use]
pub fn range_of(letter: Option<&str>) -> Option<i64> {
    let l = letter?.trim();
    RANGES_MM
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(l))
        .map(|(_, v)| *v)
}

/// The power in row `spell`, if the table has that row.
#[must_use]
pub fn power_row(rules: &RulesTables, spell: i32) -> Option<PowerRow> {
    let row = rules.spells.get(SpellId(u32::try_from(spell).ok()?))?;
    let (family, catch_animation) = clips_of(
        cell(row, "conjanim").unwrap_or_default(),
        cell(row, "catchanim").unwrap_or_default(),
    );
    let saber_throw = family == CATCH_THROW_FAMILY;
    let declared = i32::try_from(cell_int(row, "requireitemmask")).unwrap_or(0);
    Some(PowerRow {
        spell,
        cost: row.force_points.unwrap_or(0).max(0),
        range_mm: range_of(cell(row, "range")),
        conjure_ticks: ms_to_ticks(cell_int(row, "conjtime")),
        cast_ticks: ms_to_ticks(cell_int(row, "casttime")),
        catch_ticks: ms_to_ticks(cell_int(row, "catchtime")),
        impact_script: cell(row, "impactscript").map(str::to_ascii_lowercase),
        conjure_animation: family.conjure,
        hold_animation: family.hold,
        catch_animation,
        hostile: cell_int(row, "hostilesetting") == 1,
        side: PowerSide::from_cell(cell(row, "goodevil")),
        personal_range: cell(row, "range").is_some_and(|r| r.eq_ignore_ascii_case("P")),
        self_only: cell(row, "range").is_some_and(|r| r.eq_ignore_ascii_case("P"))
            || (cell_int(row, "itemtargeting") == 1 && cell_int(row, "hostilesetting") != 1),
        form_mask: i32::try_from(cell_int(row, "formmask")).unwrap_or(0).max(0),
        forbid_mask: i32::try_from(cell_int(row, "forbiditemmask")).unwrap_or(0),
        exclusion: i32::try_from(cell_int(row, "exclusion")).unwrap_or(0),
        require_mask: if declared != 0 {
            declared
        } else if saber_throw {
            REQUIRE_LIGHTSABER
        } else {
            0
        },
    })
}

/// Every impact script the table names, lowercase and without repeats: the
/// scripts module loading reads with the hook scripts (ADR-0028 decision 4).
#[must_use]
pub fn impact_scripts(rules: &RulesTables) -> BTreeSet<String> {
    rules
        .spells
        .iter()
        .filter_map(|r| cell(r, "impactscript").map(str::to_ascii_lowercase))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn milliseconds_round_half_to_even_ticks() {
        assert_eq!(ms_to_ticks(0), 0);
        assert_eq!(ms_to_ticks(-5), 0);
        assert_eq!(ms_to_ticks(1000), 60);
        assert_eq!(ms_to_ticks(170), 10); // 10.2
        assert_eq!(ms_to_ticks(1330), 80); // 79.8
        assert_eq!(ms_to_ticks(25), 2); // 1.5 -> 2
        assert_eq!(ms_to_ticks(75), 4); // 4.5 -> 4
        assert_eq!(ms_to_ticks(8 + 1), 1); // 0.54 -> 1
        assert_eq!(ms_to_ticks(i64::MAX), u64::MAX / 50);
    }

    #[test]
    fn clip_families_by_the_table_cells() {
        let hand = DEFAULT_CLIP_FAMILY;
        assert_eq!((hand.conjure, hand.hold), ("castout1", Some("castoutlp1")));
        for blank_or_other in ["hand", "dark", "", "jump"] {
            assert_eq!(clips_of(blank_or_other, ""), (hand, None));
        }
        let (up, catch) = clips_of("UP", "");
        assert_eq!(
            (up.conjure, up.hold, catch),
            ("castout3", Some("castoutlp3"), None)
        );
        // A grenade throw: no loop, no catch.
        let (grenade, catch) = clips_of("throw", "");
        assert_eq!(
            (grenade.conjure, grenade.hold, catch),
            ("throwgren", None, None)
        );
        // A thrown power whose row has a catch is a saber throw.
        let (saber, catch) = clips_of("throw", "CATCH");
        assert_eq!(
            (saber.conjure, saber.hold, catch),
            ("throwsab", Some("throwsablp"), Some("catchsab"))
        );
        // An unknown catch cell is no catch.
        assert_eq!(clips_of("throw", "?").1, None);
    }

    #[test]
    fn the_forbid_mask_is_read_from_its_column() {
        let mut source = cotoroid_rules::testing::synthetic_source();
        source.insert(
            "spells",
            cotoroid_rules::testing::table(
                &["label", "name", "forcepoints", "forbiditemmask"],
                &[
                    &["A", "1", "1", "0x003f"],
                    &["B", "1", "1", "****"],
                    &["C", "1", "1", "0"],
                ],
            ),
        );
        let rules = RulesTables::load(&source).expect("synthetic tables");
        let mask = |spell| power_row(&rules, spell).unwrap().forbid_mask;
        assert_eq!((mask(0), mask(1), mask(2)), (0x3f, 0, 0));
    }

    #[test]
    fn range_letters() {
        assert_eq!(range_of(Some("T")), Some(2_250));
        assert_eq!(range_of(Some("s")), Some(10_000));
        assert_eq!(range_of(Some("M")), Some(15_000));
        assert_eq!(range_of(Some("W")), Some(15_000));
        assert_eq!(range_of(Some("L")), Some(28_000));
        assert_eq!(range_of(Some("P")), None);
        assert_eq!(range_of(Some("?")), None);
        assert_eq!(range_of(None), None);
    }
}
