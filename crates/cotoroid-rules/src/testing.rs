// SPDX-License-Identifier: GPL-3.0-or-later

//! Hand-built synthetic tables for tests (and for other crates' tests).
//!
//! Nothing here comes from the game: every name and number is invented so that
//! expectations can be computed by hand. The set has three classes (`alpha`,
//! `beta`, `gamma`), six levels in every per-level table, a seven-row
//! experience table, six feats, three skills and four base items.
//!
//! Hand-computable facts about [`synthetic_source`]:
//!
//! | class | hit die | skill base | BAB (levels 1..6) | fortitude | reflex | will |
//! |---|---|---|---|---|---|---|
//! | alpha (0) | 10 | 2 | 1,2,3,4,5,6 | 2,3,3,4,4,5 | 0,0,1,1,1,2 | 0,0,1,1,1,2 |
//! | beta (1) | 8 | 6 | 0,1,2,3,3,4 | 0,0,1,1,1,2 | 2,3,3,4,4,5 | 2,3,3,4,4,5 |
//! | gamma (2) | 6 | 8 | 0,1,2,3,3,4 | 0,1,1,1,2,2 | 0,1,1,1,2,2 | 0,0,0,1,1,1 |
//!
//! Experience to reach levels 1..7: 0, 1000, 3000, 6000, 10000, 15000, then a
//! hex sentinel. The level cap derived from the tables is 6.

use cotoroid_formats::twoda::TwoDa;

use crate::sheet::MapSource;

/// Builds a table from column names and rows of text. `""` and `"****"` are
/// blank cells; row labels are the row indices.
///
/// # Panics
///
/// When a row has a different number of cells than there are columns (a bug in
/// the test, not a data error).
#[must_use]
pub fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in rows {
        assert_eq!(row.len(), columns.len(), "row width in a synthetic table");
        t.push_row(
            row.iter()
                .map(|c| {
                    if c.is_empty() || *c == "****" {
                        None
                    } else {
                        Some((*c).to_owned())
                    }
                })
                .collect(),
        );
    }
    t
}

/// The synthetic classes table.
#[must_use]
pub fn classes() -> TwoDa {
    table(
        &[
            "label",
            "name",
            "hitdie",
            "attackbonustable",
            "featstable",
            "savingthrowtable",
            "skillstable",
            "skillpointbase",
            "spellgaintable",
            "spellknowntable",
            "playerclass",
            "spellcaster",
            "str",
            "dex",
            "con",
            "wis",
            "int",
            "cha",
            "primaryabil",
            "alignrestrict",
            "forcedie",
            "armorclasscolumn",
            "featgain",
            "effcrlvl01",
        ],
        &[
            &[
                "Alpha", "100", "10", "T_ATK_A", "AA", "T_ST_A", "AA", "2", "****", "****", "1",
                "0", "16", "14", "14", "12", "10", "10", "STR", "0x00", "0", "AA", "AA", "1",
            ],
            &[
                "Beta", "101", "8", "T_ATK_B", "BB", "T_ST_B", "BB", "6", "BB", "****", "1", "1",
                "12", "16", "12", "14", "14", "10", "dex", "0x00", "6", "BB", "BB", "1",
            ],
            &[
                "Gamma", "102", "6", "T_ATK_B", "CC", "T_ST_C", "CC", "8", "****", "****", "0",
                "0", "10", "14", "10", "12", "16", "12", "INT", "0x00", "0", "****", "CC", "1",
            ],
        ],
    )
}

/// The synthetic experience table.
#[must_use]
pub fn exptable() -> TwoDa {
    table(
        &["level", "xp"],
        &[
            &["1", "0"],
            &["2", "1000"],
            &["3", "3000"],
            &["4", "6000"],
            &["5", "10000"],
            &["6", "15000"],
            &["7", "0x7FFFFFFF"],
        ],
    )
}

fn atk(bab: [&str; 6]) -> TwoDa {
    let rows: Vec<[&str; 1]> = bab.iter().map(|b| [*b]).collect();
    let refs: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
    table(&["bab"], &refs)
}

fn saves(fort: [&str; 6], refl: [&str; 6], will: [&str; 6]) -> TwoDa {
    let levels = ["1", "2", "3", "4", "5", "6"];
    let rows: Vec<[&str; 4]> = (0..6)
        .map(|i| [levels[i], fort[i], refl[i], will[i]])
        .collect();
    let refs: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
    table(&["level", "fortsave", "refsave", "willsave"], &refs)
}

/// The synthetic `feat` table: six feats, three class codes.
///
/// Feat 3 is granted automatically to `aa` at level 1; feat 4 to `aa` at
/// level 3 and to `bb` at level 2; feat 5 is a placeholder row.
#[must_use]
pub fn feat() -> TwoDa {
    table(
        &[
            "label",
            "name",
            "description",
            "icon",
            "mincharlevel",
            "prereqfeat1",
            "prereqfeat2",
            "successor",
            "masterfeat",
            "orreqfeat0",
            "reqskill",
            "allclassescanuse",
            "constant",
            "aa_list",
            "aa_granted",
            "aa_recom",
            "bb_list",
            "bb_granted",
            "bb_recom",
            "cc_list",
            "cc_granted",
            "cc_recom",
        ],
        &[
            &[
                "Basic", "1", "2", "ic0", "****", "****", "****", "1", "****", "****", "****", "1",
                "F_BASIC", "0", "-1", "1", "0", "-1", "****", "4", "-1", "****",
            ],
            &[
                "Advanced", "3", "4", "ic1", "2", "0", "****", "2", "****", "****", "****", "0",
                "F_ADV", "0", "-1", "****", "1", "-1", "2", "4", "-1", "****",
            ],
            &[
                "Master", "5", "6", "ic2", "4", "1", "0", "****", "1", "****", "2", "0",
                "F_MASTER", "4", "-1", "****", "4", "-1", "****", "0", "-1", "****",
            ],
            &[
                "GrantA", "7", "8", "ic3", "****", "****", "****", "****", "****", "****", "****",
                "0", "F_GRANTA", "3", "1", "****", "4", "-1", "****", "4", "-1", "****",
            ],
            &[
                "GrantB", "9", "10", "ic4", "****", "****", "****", "****", "****", "0", "****",
                "0", "F_GRANTB", "3", "3", "****", "3", "2", "****", "4", "-1", "****",
            ],
            &[
                "****", "****", "****", "****", "****", "****", "****", "****", "****", "****",
                "****", "****", "****", "****", "****", "****", "****", "****", "****", "****",
                "****", "****",
            ],
        ],
    )
}

/// The synthetic `skills` table: three skills, three class codes.
#[must_use]
pub fn skills() -> TwoDa {
    table(
        &[
            "label",
            "name",
            "description",
            "icon",
            "untrained",
            "keyability",
            "armorcheckpenalty",
            "allclassescanuse",
            "hostileskill",
            "constant",
            "aa_class",
            "aa_reco",
            "bb_class",
            "bb_reco",
            "cc_class",
            "cc_reco",
            "droidcanuse",
            "npccanuse",
        ],
        &[
            &[
                "SkillOne", "20", "21", "s0", "1", "INT", "0", "1", "0", "S_ONE", "1", "1", "0",
                "****", "0", "****", "1", "1",
            ],
            &[
                "SkillTwo", "22", "23", "s1", "0", "DEX", "1", "1", "0", "S_TWO", "0", "****", "1",
                "1", "0", "****", "1", "1",
            ],
            &[
                "SkillThree",
                "24",
                "25",
                "s2",
                "0",
                "STR",
                "0",
                "1",
                "0",
                "S_THREE",
                "1",
                "2",
                "0",
                "****",
                "0",
                "****",
                "0",
                "1",
            ],
        ],
    )
}

/// The synthetic `featgain` table: six levels.
#[must_use]
pub fn featgain() -> TwoDa {
    table(
        &[
            "label", "aa_reg", "aa_bon", "bb_reg", "bb_bon", "cc_reg", "cc_bon",
        ],
        &[
            &["1", "1", "0", "1", "0", "0", "0"],
            &["2", "0", "0", "0", "0", "1", "0"],
            &["3", "1", "0", "0", "0", "0", "0"],
            &["4", "0", "1", "1", "0", "1", "1"],
            &["5", "1", "0", "0", "0", "0", "0"],
            &["6", "0", "0", "0", "1", "1", "0"],
        ],
    )
}

/// The synthetic `classpowergain` table: only class code `bb` gains powers.
#[must_use]
pub fn classpowergain() -> TwoDa {
    table(
        &["label", "bb"],
        &[
            &["1", "1"],
            &["2", "1"],
            &["3", "2"],
            &["4", "1"],
            &["5", "1"],
            &["6", "2"],
        ],
    )
}

/// The synthetic `acbonus` table: seven rows, row `n` is level `n`.
#[must_use]
pub fn acbonus() -> TwoDa {
    table(
        &["aa", "bb"],
        &[
            &["0", "2"],
            &["0", "2"],
            &["0", "3"],
            &["1", "3"],
            &["1", "4"],
            &["2", "4"],
            &["2", "5"],
        ],
    )
}

/// The synthetic `baseitems` table. Item 0 is a one-handed melee weapon
/// (1d8, threatens 19-20, x2); item 1 a ranged weapon (2d6, threatens 20, x3);
/// item 2 armour; item 3 an unused placeholder; item 4 clothing (`dexbonus`
/// -1, no cap).
#[must_use]
pub fn baseitems() -> TwoDa {
    table(
        &[
            "label",
            "name",
            "equipableslots",
            "itemclass",
            "weaponwield",
            "weapontype",
            "damageflags",
            "weaponsize",
            "rangedweapon",
            "maxattackrange",
            "prefattackdist",
            "minrange",
            "maxrange",
            "numdice",
            "dietoroll",
            "critthreat",
            "crithitmult",
            "baseac",
            "dexbonus",
            "reqfeat0",
            "reqfeat1",
            "reqfeat2",
            "reqfeat3",
            "reqfeat4",
            "ammunitiontype",
            "specfeat",
            "focfeat",
            "basecost",
            "itemtype",
        ],
        &[
            &[
                "Blade", "30", "0x0010", "i_blade", "2", "3", "1", "3", "****", "****", "1.5", "0",
                "100", "1", "8", "2", "2", "****", "0", "0", "****", "****", "****", "****",
                "****", "2", "1", "2.5", "1",
            ],
            &[
                "Rifle", "31", "0x0030", "i_rifle", "5", "1", "4", "4", "1", "28", "20", "0",
                "-46", "2", "6", "1", "3", "****", "0", "1", "2", "****", "****", "****", "1",
                "****", "****", "5", "2",
            ],
            &[
                "Plate", "32", "0x0002", "i_plate", "****", "****", "****", "****", "****", "****",
                "****", "0", "100", "****", "****", "****", "****", "5", "2", "****", "****",
                "****", "****", "****", "****", "****", "****", "9", "3",
            ],
            &[
                "****", "****", "****", "****", "****", "****", "****", "****", "****", "****",
                "****", "****", "****", "****", "****", "****", "****", "****", "****", "****",
                "****", "****", "****", "****", "****", "****", "****", "****", "****",
            ],
            &[
                "Clothes",
                "33",
                "0x0002",
                "i_clothes",
                "****",
                "****",
                "****",
                "****",
                "****",
                "****",
                "****",
                "0",
                "100",
                "****",
                "****",
                "****",
                "****",
                "0",
                "-1",
                "****",
                "****",
                "****",
                "****",
                "****",
                "****",
                "****",
                "****",
                "1",
                "3",
            ],
        ],
    )
}

/// The synthetic `racialtypes` table.
#[must_use]
pub fn racialtypes() -> TwoDa {
    table(
        &[
            "label",
            "name",
            "appearance",
            "stradjust",
            "dexadjust",
            "conadjust",
            "intadjust",
            "wisadjust",
            "chaadjust",
            "endurance",
            "playerrace",
            "toolsetdefaultclass",
        ],
        &[
            &[
                "Folk", "40", "1", "0", "0", "0", "0", "0", "0", "30", "1", "0",
            ],
            &[
                "Machine", "41", "2", "0", "0", "0", "0", "0", "0", "****", "0", "****",
            ],
        ],
    )
}

/// The synthetic `creaturesize` table.
#[must_use]
pub fn creaturesize() -> TwoDa {
    table(
        &["label", "acattackmod", "strref"],
        &[
            &["Small", "1", "****"],
            &["Medium", "****", "****"],
            &["Large", "-1", "****"],
        ],
    )
}

/// The synthetic `appearance` table.
#[must_use]
pub fn appearance() -> TwoDa {
    table(
        &[
            "label",
            "race",
            "racialtype",
            "sizecategory",
            "hitradius",
            "perspace",
            "creperspace",
            "prefatckdist",
            "hitdist",
            "abortonparry",
            "modela",
        ],
        &[
            &[
                "App0", "r0", "20", "1", "0.4", "0.5", "0.25", "1", "1.25", "0", "ma",
            ],
            &[
                "App1", "****", "20", "2", "0.5", "0.75", "0.5", "1.5", "1.5", "1", "mb",
            ],
            &[
                "App2", "r2", "20", "0", "2", "1", "0.5", "2", "2", "0", "mc",
            ],
        ],
    )
}

/// The synthetic `spells` table.
#[must_use]
pub fn spells() -> TwoDa {
    table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
        ],
        &[
            &["PowerOne", "50", "1", "****", "1", "ip0"],
            &["PowerTwo", "51", "3", "0", "1", "ip1"],
            &["PowerThree", "52", "5", "1", "2", "ip2"],
        ],
    )
}

/// The synthetic `xptable` table: two levels, challenge ratings 0 to 2.
#[must_use]
pub fn xptable() -> TwoDa {
    table(
        &["level", "c0", "c1", "c2"],
        &[&["1", "20", "40", "80"], &["2", "15", "30", "****"]],
    )
}

/// A complete, consistent synthetic table set.
#[must_use]
pub fn synthetic_source() -> MapSource {
    let mut source = MapSource::new();
    source
        .insert("classes", classes())
        .insert("exptable", exptable())
        .insert("xptable", xptable())
        .insert("feat", feat())
        .insert("skills", skills())
        .insert("baseitems", baseitems())
        .insert("racialtypes", racialtypes())
        .insert("creaturesize", creaturesize())
        .insert("appearance", appearance())
        .insert("featgain", featgain())
        .insert("classpowergain", classpowergain())
        .insert("acbonus", acbonus())
        .insert("spells", spells())
        .insert("t_atk_a", atk(["1", "2", "3", "4", "5", "6"]))
        .insert("t_atk_b", atk(["0", "1", "2", "3", "3", "4"]))
        .insert(
            "t_st_a",
            saves(
                ["2", "3", "3", "4", "4", "5"],
                ["0", "0", "1", "1", "1", "2"],
                ["0", "0", "1", "1", "1", "2"],
            ),
        )
        .insert(
            "t_st_b",
            saves(
                ["0", "0", "1", "1", "1", "2"],
                ["2", "3", "3", "4", "4", "5"],
                ["2", "3", "3", "4", "4", "5"],
            ),
        )
        .insert(
            "t_st_c",
            saves(
                ["0", "1", "1", "1", "2", "2"],
                ["0", "1", "1", "1", "2", "2"],
                ["0", "0", "0", "1", "1", "1"],
            ),
        );
    source
}
