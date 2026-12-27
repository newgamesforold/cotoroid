// SPDX-License-Identifier: GPL-3.0-or-later
//! What making a character needs, made here: three classes, faces with bodies, skills, feats and names.

use cotoroid_formats::gff::{FileType, Gff, Value};
use cotoroid_formats::ltr::{LETTERS_KOTOR, LetterSet, Ltr};
use cotoroid_formats::mdl::synthetic::SyntheticModel;
use cotoroid_rules::TableSource;
use cotoroid_rules::testing::{synthetic_source, table};
use siloxide::prelude::BoxError;

use super::hall::{body, part};

/// The names and descriptions, by the numbers that the tables have for them.
const TEXTS: [(usize, &str); 24] = [
    (1, "Steady Hand"),
    (
        2,
        "Prerequisites:\n\nThe character does not tremble, whatever happens.\nIt helps with everything that needs calm.",
    ),
    (3, "Quick Step"),
    (4, "The character is where nobody expects them to be."),
    (7, "Armor Proficiency: Heavy"),
    (8, "The character can move in the heaviest armor there is."),
    (9, "Weapon Proficiency: Blade"),
    (10, "The character knows which end of a blade to hold."),
    (11, "Old Grudge"),
    (
        12,
        "The character remembers everyone who has ever wronged them.",
    ),
    (20, "Machines"),
    (
        21,
        "How well the character gets on with machines of every kind, and how fast they mend what others have broken.",
    ),
    (22, "Sneaking"),
    (23, "How quietly the character goes about their business."),
    (24, "Lifting"),
    (
        25,
        "How much the character can carry up a flight of stairs.",
    ),
    (26, "Talking"),
    (27, "How readily others believe what the character says."),
    (100, "Guard"),
    (101, "Ranger"),
    (102, "Rogue"),
    (
        200,
        "Guards stand in the door until everyone else is out. They can take more than others and hit harder, but they have not read much.\n\nWhoever travels with a guard sleeps well.",
    ),
    (
        201,
        "Rangers know a little of everything and find their way in every place. They are as good with their hands as with a map.",
    ),
    (
        202,
        "Rogues live by their wits. What they lack in strength they make up with everything that they have picked up on the way.",
    ),
];

pub fn texts() -> Vec<String> {
    let text = |at| {
        let own = TEXTS.iter().find(|(number, _)| *number == at);
        own.map_or_else(|| format!("text {at}"), |(_, text)| (*text).to_owned())
    };
    (0..210).map(text).collect()
}

/// A body in clothes and one without for a man and a woman, and their heads.
pub fn models() -> Vec<SyntheticModel> {
    let mut all: Vec<SyntheticModel> = ["people_ma", "people_mb", "people_fa", "people_fb"]
        .map(|name| body(name, "cloth"))
        .into();
    all.push(part(
        "people_m1",
        [0.0, 0.0, 0.12],
        [0.2, 0.22, 0.26],
        "skin",
    ));
    all.push(part(
        "people_f1",
        [0.0, 0.0, 0.12],
        [0.18, 0.2, 0.24],
        "skin",
    ));
    all.push(part(
        "people_f2",
        [0.0, 0.0, 0.14],
        [0.22, 0.2, 0.28],
        "metal",
    ));
    all
}

pub fn files() -> Result<Vec<(String, Vec<u8>)>, BoxError> {
    let mut source = synthetic_source();
    let class = |label, name, about, die, code, points, scores: [&'static str; 6]| {
        let [
            strength,
            dexterity,
            constitution,
            wisdom,
            intelligence,
            charisma,
        ] = scores;
        let (attack, saves) = match code {
            "AA" => ("T_ATK_A", "T_ST_A"),
            "BB" => ("T_ATK_B", "T_ST_B"),
            _ => ("T_ATK_B", "T_ST_C"),
        };
        let bonus = if code == "CC" { "****" } else { code };
        [
            label,
            name,
            about,
            die,
            attack,
            code,
            saves,
            code,
            points,
            "****",
            "****",
            "1",
            "0",
            strength,
            dexterity,
            constitution,
            wisdom,
            intelligence,
            charisma,
            "STR",
            "0x00",
            "0",
            bonus,
            code,
            "1",
        ]
    };
    let classes = [
        class(
            "Soldier",
            "100",
            "200",
            "10",
            "AA",
            "2",
            ["16", "14", "14", "12", "10", "10"],
        ),
        class(
            "Scout",
            "101",
            "201",
            "8",
            "BB",
            "6",
            ["12", "16", "12", "12", "14", "10"],
        ),
        class(
            "Scoundrel",
            "102",
            "202",
            "6",
            "CC",
            "8",
            ["10", "14", "10", "12", "16", "12"],
        ),
    ];
    let columns = [
        "label",
        "name",
        "description",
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
    ];
    let rows: Vec<&[&str]> = classes.iter().map(<[_; 25]>::as_slice).collect();
    source.insert("classes", table(&columns, &rows));

    // Whoever is second in this table has the feat of the first to thank for theirs.
    let feat = |label, name, about, icon, needs, constant, lists: [&'static str; 3]| {
        let [guard, ranger, rogue] = lists;
        let granted = |list| if list == "3" { "1" } else { "-1" };
        [
            label,
            name,
            about,
            icon,
            "****",
            needs,
            "****",
            "****",
            "****",
            "****",
            "****",
            "0",
            constant,
            guard,
            granted(guard),
            "1",
            ranger,
            granted(ranger),
            "****",
            rogue,
            granted(rogue),
            "****",
        ]
    };
    let feats = [
        feat(
            "Basic",
            "1",
            "2",
            "ic_calm",
            "****",
            "F_BASIC",
            ["0", "0", "0"],
        ),
        feat(
            "Quick",
            "3",
            "4",
            "ic_step",
            "****",
            "F_QUICK",
            ["0", "0", "0"],
        ),
        feat(
            "Heavy",
            "7",
            "8",
            "ic_calm",
            "****",
            "F_HEAVY",
            ["3", "4", "4"],
        ),
        feat(
            "Blade",
            "9",
            "10",
            "ic_step",
            "****",
            "F_BLADE",
            ["3", "3", "3"],
        ),
        feat(
            "Grudge",
            "11",
            "12",
            "ic_none",
            "0",
            "F_GRUDGE",
            ["0", "0", "0"],
        ),
    ];
    let columns = [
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
    ];
    let rows: Vec<&[&str]> = feats.iter().map(<[_; 22]>::as_slice).collect();
    source.insert("feat", table(&columns, &rows));

    let columns = [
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
    ];
    source.insert(
        "skills",
        table(
            &columns,
            &[
                &[
                    "Machines", "20", "21", "s0", "1", "INT", "0", "1", "0", "S_ONE", "0", "2",
                    "1", "1", "1", "1", "1", "1",
                ],
                &[
                    "Sneaking", "22", "23", "s1", "0", "DEX", "1", "1", "0", "S_TWO", "0", "****",
                    "1", "2", "1", "2", "1", "1",
                ],
                &[
                    "Lifting", "24", "25", "s2", "0", "STR", "0", "1", "0", "S_THREE", "1", "1",
                    "0", "****", "0", "****", "0", "1",
                ],
                &[
                    "Talking", "26", "27", "s3", "1", "CHA", "0", "1", "0", "S_FOUR", "0", "****",
                    "0", "****", "1", "3", "0", "1",
                ],
            ],
        ),
    );
    source.insert(
        "appearance",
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
                "modeltype",
                "modela",
                "modelb",
                "texa",
                "texb",
                "normalhead",
                "backuphead",
                "walkdist",
                "rundist",
            ],
            &[
                &[
                    "syn", "syn_mc", "6", "1", "0.4", "0.5", "0.25", "1", "1.25", "0", "F", "****",
                    "****", "****", "****", "****", "****", "1.6", "4.0",
                ],
                &[
                    "man",
                    "****",
                    "6",
                    "1",
                    "0.4",
                    "0.5",
                    "0.25",
                    "1",
                    "1.25",
                    "0",
                    "B",
                    "people_ma",
                    "people_mb",
                    "****",
                    "****",
                    "0",
                    "0",
                    "1.6",
                    "4.0",
                ],
                &[
                    "woman",
                    "****",
                    "6",
                    "1",
                    "0.4",
                    "0.5",
                    "0.25",
                    "1",
                    "1.25",
                    "0",
                    "B",
                    "people_fa",
                    "people_fb",
                    "****",
                    "****",
                    "1",
                    "1",
                    "1.6",
                    "4.0",
                ],
                &[
                    "other",
                    "****",
                    "6",
                    "1",
                    "0.4",
                    "0.5",
                    "0.25",
                    "1",
                    "1.25",
                    "0",
                    "B",
                    "people_fa",
                    "people_fb",
                    "****",
                    "****",
                    "2",
                    "2",
                    "1.6",
                    "4.0",
                ],
                &[
                    "lost", "****", "6", "1", "0.4", "0.5", "0.25", "1", "1.25", "0", "B",
                    "nobody_a", "nobody_b", "****", "****", "2", "2", "1.6", "4.0",
                ],
            ],
        ),
    );

    let mut files = Vec::new();
    for name in [
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "appearance",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ] {
        let found = source.fetch(name)?.ok_or("a table is missing")?;
        files.push((format!("{name}.2da"), found.table.to_binary()?));
    }
    let portraits = table(
        &[
            "baseresref",
            "sex",
            "race",
            "forpc",
            "appearancenumber",
            "appearance_s",
            "appearance_l",
        ],
        &[
            &["po_f1", "1", "6", "1", "2", "2", "2"],
            &["po_f2", "1", "6", "1", "3", "3", "3"],
            &["po_f3", "1", "6", "1", "4", "4", "4"],
            &["po_m1", "0", "6", "1", "1", "1", "1"],
        ],
    );
    let heads = table(
        &["label", "head"],
        &[
            &["0", "people_m1"],
            &["1", "people_f1"],
            &["2", "people_f2"],
        ],
    );
    let filter = table(&["name"], &[&["Bad"]]);
    for (name, table) in [
        ("portraits", portraits),
        ("heads", heads),
        ("namefilter", filter),
    ] {
        files.push((format!("{name}.2da"), table.to_binary()?));
    }
    for name in ["humanm", "humanf", "humanl"] {
        files.push((format!("{name}.ltr"), letters()?.to_bytes()));
    }
    let mut clothes = Gff::new(FileType(*b"UTI "));
    clothes.root.push("BaseItem", Value::Int(2));
    clothes.root.push("TextureVar", Value::Byte(1));
    files.push(("g_a_clothes01.uti".to_owned(), clothes.to_bytes()?));
    for (name, color, size) in [
        ("po_f1", [205, 160, 130], 24.0),
        ("po_f2", [150, 155, 165], 28.0),
        ("po_f3", [120, 90, 70], 22.0),
        ("po_m1", [190, 140, 110], 26.0),
        ("ic_calm", [102, 219, 255], 18.0),
        ("ic_step", [255, 204, 92], 14.0),
    ] {
        files.push((format!("{name}.tga"), disc(color, size)));
    }
    Ok(files)
}

/// A disc on a dark ground, as a picture of 64 by 64 pixels.
fn disc(color: [u8; 3], radius: f32) -> Vec<u8> {
    let mut bytes = vec![0; 18];
    bytes[2] = 2;
    bytes[12] = 64;
    bytes[14] = 64;
    bytes[16] = 24;
    // The first row is the top one.
    bytes[17] = 0x20;
    for y in 0..64 {
        for x in 0..64 {
            let far = (x as f32 - 31.5).hypot(y as f32 - 31.5);
            let [r, g, b] = if far < radius { color } else { [22, 30, 42] };
            bytes.extend([b, g, r]);
        }
    }
    bytes
}

/// Names in which every letter comes as often as any other.
fn letters() -> Result<Ltr, BoxError> {
    let count = LETTERS_KOTOR;
    let run: Vec<f32> = (1..=count).map(|at| at as f32 / count as f32).collect();
    let set = || LetterSet {
        start: run.clone(),
        mid: run.clone(),
        end: run.clone(),
    };
    let pairs = (0..count).map(|_| set()).collect();
    let threes = (0..count * count).map(|_| set()).collect();
    Ltr::from_parts(count, set(), pairs, threes).ok_or_else(|| "no names".into())
}
