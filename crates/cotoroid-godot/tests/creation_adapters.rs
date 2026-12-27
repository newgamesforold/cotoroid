// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The character creation adapter (ADR-0044, piece d) without a Godot
//! process, on a synthetic loose-content profile: hand-built 2DAs (three
//! creation classes and a fourth player class, skills, feats, portraits, a
//! name filter, split-body appearances and heads), LTR name tables built in
//! code and a hand-built clothes UTI. The `CotoroidWorld` calls only convert
//! the [`Val`] trees tested here, so the contract (keys, values, issue texts,
//! the `--pc-*` strings, the preview body, random names and the load-time
//! refusal) is checked on the engine-free layer. No game content.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use cotoroid_core::TalkTable;
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_formats::ltr::{LETTERS_KOTOR, LetterSet, Ltr};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_godot::creation::{CreationData, Draft, RANDOM_NAME_LETTERS, Val, refuse_illegal};
use cotoroid_resources::{DirectoryProvider, ProviderKind, ResourceManager, SharedProvider};
use cotoroid_rules::TableSource;
use cotoroid_rules::testing::{synthetic_source, table};

const SOLDIER: i64 = 0;
const SCOUT: i64 = 1;

fn classes_2da() -> TwoDa {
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
    table(
        &columns,
        &[
            &[
                "Soldier", "100", "200", "10", "T_ATK_A", "AA", "T_ST_A", "AA", "2", "****",
                "****", "1", "0", "16", "14", "14", "12", "10", "10", "STR", "0x00", "0", "AA",
                "AA", "1",
            ],
            &[
                "Scout", "101", "201", "8", "T_ATK_B", "BB", "T_ST_B", "BB", "6", "****", "****",
                "1", "0", "12", "16", "12", "12", "14", "10", "DEX", "0x00", "0", "BB", "BB", "1",
            ],
            &[
                "Scoundrel",
                "102",
                "202",
                "6",
                "T_ATK_B",
                "CC",
                "T_ST_C",
                "CC",
                "8",
                "****",
                "****",
                "1",
                "0",
                "10",
                "14",
                "10",
                "12",
                "16",
                "12",
                "INT",
                "0x00",
                "0",
                "****",
                "CC",
                "1",
            ],
            &[
                "JediX", "103", "203", "10", "T_ATK_A", "AA", "T_ST_A", "AA", "2", "****", "****",
                "1", "0", "16", "14", "14", "12", "10", "10", "STR", "0x00", "0", "AA", "AA", "1",
            ],
        ],
    )
}

/// The shared synthetic feats with row 5 made "Chain": on every list, needs
/// the first feat.
fn feat_2da() -> TwoDa {
    let t = cotoroid_rules::testing::feat();
    let chain = [
        "Chain", "11", "12", "ic5", "****", "0", "****", "****", "****", "****", "****", "0",
        "F_CHAIN", "0", "-1", "****", "0", "-1", "****", "0", "-1", "****",
    ];
    let mut fixed = TwoDa::new(t.columns.clone());
    for r in 0..5 {
        fixed.push_row(
            (0..t.columns.len())
                .map(|c| t.cell(r, c).map(str::to_owned))
                .collect(),
        );
    }
    fixed.push_row(
        chain
            .iter()
            .map(|c| (*c != "****").then(|| (*c).to_owned()))
            .collect(),
    );
    fixed
}

/// `t` with an added column of one value per row.
fn with_column(t: &TwoDa, name: &str, values: &[&str]) -> TwoDa {
    let mut columns = t.columns.clone();
    columns.push(name.to_owned());
    let mut out = TwoDa::new(columns);
    for r in 0..t.row_count() {
        let mut row: Vec<Option<String>> = (0..t.columns.len())
            .map(|c| t.cell(r, c).map(str::to_owned))
            .collect();
        row.push(
            values
                .get(r)
                .and_then(|v| (*v != "****").then(|| (*v).to_owned())),
        );
        out.push_row(row);
    }
    out
}

fn appearance_2da() -> TwoDa {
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
        ],
        &[
            &[
                "App0", "r0", "20", "1", "0.4", "0.5", "0.25", "1", "1.25", "0", "B", "Body_A",
                "Body_A_B", "Tex_A", "Tex_B", "1", "0",
            ],
            &[
                "App1", "****", "20", "2", "0.5", "0.75", "0.5", "1.5", "1.5", "1", "B", "Body_F",
                "Body_F_B", "Tex_F", "Tex_FB", "****", "0",
            ],
            // Not a split body.
            &[
                "App2", "r2", "20", "0", "2", "1", "0.5", "2", "2", "0", "S", "mc", "****", "****",
                "****", "****", "****",
            ],
        ],
    )
}

fn portraits_2da() -> TwoDa {
    table(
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
            &["po_f0", "1", "6", "1", "1", "1", "1"],
            &["po_x", "1", "6", "0", "0", "0", "0"],
            &["po_m0", "0", "6", "1", "0", "0", "0"],
            &["po_other", "1", "5", "1", "0", "0", "0"],
            &["po_f1", "1", "6", "1", "1", "****", "1"],
        ],
    )
}

fn heads_2da() -> TwoDa {
    table(
        &["label", "head"],
        &[&["h0", "Head_Backup"], &["h1", "Head_Normal"]],
    )
}

/// A name table of `LETTERS_KOTOR` letters in which every letter is equally
/// likely everywhere (cumulative values).
fn uniform_ltr() -> Ltr {
    let n = LETTERS_KOTOR;
    #[allow(clippy::cast_precision_loss)]
    let run: Vec<f32> = (0..n)
        .map(|i| {
            if i + 1 == n {
                1.0
            } else {
                (i + 1) as f32 / n as f32
            }
        })
        .collect();
    let set = || LetterSet {
        start: run.clone(),
        mid: run.clone(),
        end: run.clone(),
    };
    Ltr::from_parts(
        n,
        set(),
        (0..n).map(|_| set()).collect(),
        (0..n * n).map(|_| set()).collect(),
    )
    .unwrap()
}

fn clothes_uti() -> Vec<u8> {
    let mut gff = Gff::new(cotoroid_formats::gff::FileType(*b"UTI "));
    gff.root.push("BaseItem", Value::Int(2));
    gff.root.push("TextureVar", Value::Byte(3));
    gff.to_bytes().unwrap()
}

/// The loose content: the synthetic rules tables with the creation ones laid
/// over them, written as files.
fn write_content(dir: &Path, with_ltr: bool, with_clothes: bool) {
    let mut source = synthetic_source();
    source
        .insert("classes", classes_2da())
        .insert("feat", feat_2da())
        .insert("appearance", appearance_2da())
        .insert(
            "baseitems",
            with_column(
                &cotoroid_rules::testing::baseitems(),
                "bodyvar",
                &["****", "****", "b", "****", "****"],
            ),
        );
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
        let fetched = source.fetch(name).unwrap().expect(name);
        std::fs::write(
            dir.join(format!("{name}.2da")),
            fetched.table.to_binary().unwrap(),
        )
        .unwrap();
    }
    for (name, t) in [
        ("portraits", portraits_2da()),
        ("heads", heads_2da()),
        ("namefilter", table(&["name"], &[&["Bad"], &["****"]])),
    ] {
        std::fs::write(dir.join(format!("{name}.2da")), t.to_binary().unwrap()).unwrap();
    }
    if with_ltr {
        let bytes = uniform_ltr().to_bytes();
        for name in ["humanm", "humanf", "humanl"] {
            std::fs::write(dir.join(format!("{name}.ltr")), &bytes).unwrap();
        }
    }
    if with_clothes {
        std::fs::write(dir.join("g_a_clothes01.uti"), clothes_uti()).unwrap();
    }
}

fn talk() -> TalkTable {
    let mut tlk = Tlk::new(0);
    for i in 0..300 {
        tlk.push(TlkRecord::with_text(&format!("text {i}")).unwrap());
    }
    TalkTable::parse(tlk.to_bytes().unwrap()).unwrap()
}

fn manager(dir: &Path) -> ResourceManager {
    let provider = DirectoryProvider::scan("content", ProviderKind::Override, dir, false).unwrap();
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    ResourceManager::from_layers(layers).unwrap()
}

fn data_with(
    with_ltr: bool,
    with_clothes: bool,
) -> (tempfile::TempDir, ResourceManager, CreationData) {
    let dir = tempfile::tempdir().unwrap();
    write_content(dir.path(), with_ltr, with_clothes);
    let m = manager(dir.path());
    let data = CreationData::load(&m, Some(talk())).unwrap();
    (dir, m, data)
}

fn data() -> (tempfile::TempDir, ResourceManager, CreationData) {
    data_with(true, true)
}

fn draft(class: i64) -> Draft {
    Draft {
        class: Some(i32::try_from(class).unwrap()),
        gender: Some(1),
        first: "Ana".into(),
        last: "Vel".into(),
        ..Draft::default()
    }
}

fn ints(v: &Val) -> Vec<i64> {
    v.as_arr()
        .unwrap()
        .iter()
        .map(|x| x.as_int().unwrap())
        .collect()
}

fn texts(v: &Val) -> Vec<String> {
    v.as_arr()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_profile_with_no_classes_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path());
    let e = CreationData::load(&m, None).unwrap_err();
    assert!(e.0.contains("classes"), "{e}");
}

#[test]
fn the_view_has_the_contract_keys_and_the_cores_numbers() {
    let (_dir, _m, data) = data();
    let v = data.view(&draft(SCOUT));
    for key in [
        "ok",
        "error",
        "classes",
        "class",
        "gender",
        "portraits",
        "point_buy",
        "recommended",
        "skill_points",
        "skill_points_left",
        "skills",
        "granted_feats",
        "feat_picks",
        "feats",
        "chosen_feats",
        "sheet",
        "issues",
        "ability_used_by",
    ] {
        assert!(v.get(key).is_some(), "key {key}");
    }
    assert_eq!(v.get("ok").unwrap().as_bool(), Some(true));
    assert_eq!(v.get("class").unwrap().as_int(), Some(SCOUT));
    assert_eq!(v.get("gender").unwrap().as_int(), Some(1));
    assert!(
        texts(v.get("issues").unwrap()).is_empty(),
        "the draft is legal"
    );

    // Three creation classes, the fourth player class left out; the names
    // are the talk table's.
    let classes = v.get("classes").unwrap().as_arr().unwrap();
    assert_eq!(classes.len(), 3);
    let scout = &classes[1];
    assert_eq!(scout.get("row").unwrap().as_int(), Some(SCOUT));
    assert_eq!(scout.get("name").unwrap().as_str(), Some("text 101"));
    assert_eq!(scout.get("description").unwrap().as_str(), Some("text 201"));
    assert_eq!(scout.get("hit_die").unwrap().as_int(), Some(8));
    assert_eq!(ints(scout.get("default_abilities").unwrap()).len(), 6);

    // The female portraits offered to the player: rows 0 and 4 (row 1 is not
    // for the player, row 3 is another race).
    let portraits = v.get("portraits").unwrap().as_arr().unwrap();
    let rows: Vec<i64> = portraits
        .iter()
        .map(|p| p.get("row").unwrap().as_int().unwrap())
        .collect();
    assert_eq!(rows, [0, 4]);
    assert_eq!(
        portraits[0].get("base_resref").unwrap().as_str(),
        Some("po_f0")
    );

    // The point buy at the class defaults.
    let pb = v.get("point_buy").unwrap();
    assert_eq!(pb.get("pool").unwrap().as_int(), Some(30));
    assert_eq!(pb.get("abilities").unwrap().as_arr().unwrap().len(), 6);
    assert_eq!(pb.get("in_range").unwrap().as_bool(), Some(true));
    let spent = pb.get("spent").unwrap().as_int().unwrap();
    assert_eq!(pb.get("left").unwrap().as_int(), Some(30 - spent));

    // The scout's 20 skill points (the core's own test pins the number), the
    // template's 12 spent on SkillTwo to 4 and the others to 2.
    assert_eq!(v.get("skill_points").unwrap().as_int(), Some(20));
    assert_eq!(v.get("skill_points_left").unwrap().as_int(), Some(8));
    let rec = v.get("recommended").unwrap();
    let skills = rec.get("skills").unwrap();
    assert_eq!(skills.get_int(1).unwrap().as_int(), Some(4));
    assert_eq!(skills.get_int(0).unwrap().as_int(), Some(2));
    assert_eq!(ints(rec.get("feats").unwrap()), [0]);

    // The skills: class flag, cost, cap, ranks and the key ability.
    let list = v.get("skills").unwrap().as_arr().unwrap();
    assert_eq!(list.len(), 3);
    let two = &list[1];
    assert_eq!(two.get("name").unwrap().as_str(), Some("text 22"));
    assert_eq!(two.get("description").unwrap().as_str(), Some("text 23"));
    assert_eq!(two.get("icon").unwrap().as_str(), Some("s1"));
    assert_eq!(two.get("class_skill").unwrap().as_bool(), Some(true));
    assert_eq!(two.get("cost").unwrap().as_int(), Some(1));
    assert_eq!(two.get("max_rank").unwrap().as_int(), Some(4));
    assert_eq!(two.get("ranks").unwrap().as_int(), Some(4));
    assert_eq!(two.get("key_ability").unwrap().as_int(), Some(1));
    // Dexterity's skills, by name.
    let used_by = v.get("ability_used_by").unwrap().as_arr().unwrap();
    assert_eq!(used_by.len(), 6);
    assert_eq!(texts(&used_by[1]), ["text 22"]);
    assert_eq!(texts(&used_by[0]), ["text 24"]);

    // The scout's pick is the first feat; the candidates carry names and
    // the reasons they cannot be taken.
    assert_eq!(ints(v.get("chosen_feats").unwrap()), [0]);
    assert_eq!(v.get("feat_picks").unwrap().as_int(), Some(1));
    let feats = v.get("feats").unwrap().as_arr().unwrap();
    let chain = feats
        .iter()
        .find(|f| f.get("row").unwrap().as_int() == Some(5))
        .unwrap();
    assert_eq!(chain.get("name").unwrap().as_str(), Some("text 11"));
    // The sheet.
    let sheet = v.get("sheet").unwrap();
    assert!(sheet.get("vitality").unwrap().as_int().is_some());
    assert_eq!(ints(sheet.get("saves").unwrap()).len(), 3);
}

#[test]
fn the_soldier_has_a_granted_feat_and_a_feat_that_needs_another() {
    let (_dir, _m, data) = data();
    let v = data.view(&draft(SOLDIER));
    let granted = v.get("granted_feats").unwrap().as_arr().unwrap();
    assert_eq!(granted.len(), 1);
    assert_eq!(granted[0].get("row").unwrap().as_int(), Some(3));
    assert_eq!(granted[0].get("name").unwrap().as_str(), Some("text 7"));
    let feats = v.get("feats").unwrap().as_arr().unwrap();
    let chain = feats
        .iter()
        .find(|f| f.get("row").unwrap().as_int() == Some(5))
        .unwrap();
    // Chain needs Basic, named by the talk table.
    assert_eq!(chain.get("refusal").unwrap().as_str(), Some("needs text 1"));
    let basic = feats
        .iter()
        .find(|f| f.get("row").unwrap().as_int() == Some(0))
        .unwrap();
    assert_eq!(basic.get("refusal").unwrap().as_str(), Some(""));
    // Basic is the recommended pick, held beside the granted feat.
    assert_eq!(ints(v.get("chosen_feats").unwrap()), [0]);
}

/// KotOR II's main character starts with more feats than its class gives a
/// companion. They are granted too, not picked.
#[test]
fn the_main_characters_own_starting_feats_are_granted() {
    let dir = tempfile::tempdir().unwrap();
    write_content(dir.path(), true, true);
    // On the second feat, and for the soldier's feat table only.
    let feats = with_column(&feat_2da(), "aa_pc_granted", &["****", "1"]);
    std::fs::write(dir.path().join("feat.2da"), feats.to_binary().unwrap()).unwrap();
    let data = CreationData::load(&manager(dir.path()), Some(talk())).unwrap();
    let v = data.view(&draft(SOLDIER));
    let granted: Vec<_> = v.get("granted_feats").unwrap().as_arr().unwrap().to_vec();
    let rows: Vec<_> = granted
        .iter()
        .map(|f| f.get("row").unwrap().as_int())
        .collect();
    assert_eq!(rows, [Some(3), Some(1)]);
    assert!(
        granted
            .iter()
            .all(|f| f.get("name").unwrap().as_str().unwrap().starts_with("text"))
    );
    assert_eq!(ints(v.get("chosen_feats").unwrap()), [0]);
}

#[test]
fn the_default_draft_is_the_default_player() {
    let (_dir, _m, data) = data();
    let v = data.view(&Draft::default());
    assert_eq!(v.get("ok").unwrap().as_bool(), Some(true));
    // The default class is the scout (the label), the default gender female.
    assert_eq!(v.get("class").unwrap().as_int(), Some(SCOUT));
    assert_eq!(v.get("gender").unwrap().as_int(), Some(1));
    // It has no name, so the creation check does not pass it.
    assert!(!data.check(&Draft::default().spec()).is_empty());
}

#[test]
fn issues_name_the_rule() {
    let (_dir, _m, data) = data();
    let issues = |d: Draft| data.check(&d.spec());
    assert_eq!(issues(draft(SCOUT)), Vec::<String>::new());

    let low = Draft {
        abilities: Some([7, 8, 8, 8, 8, 19]),
        ..draft(SCOUT)
    };
    let found = issues(low);
    assert!(
        found.contains(&"Strength 7 is below the minimum 8".to_owned()),
        "{found:?}"
    );
    assert!(
        found.contains(&"Charisma 19 is above the maximum 18".to_owned()),
        "{found:?}"
    );

    let over = Draft {
        abilities: Some([18, 18, 8, 8, 8, 8]),
        ..draft(SCOUT)
    };
    assert!(
        issues(over).contains(&"The abilities cost 32 points, only 30 can be spent".to_owned())
    );

    let long = Draft {
        last: "Averyveryverylongname".into(),
        ..draft(SCOUT)
    };
    assert!(issues(long).contains(&"Name is longer than 18 characters".to_owned()));

    let filtered = Draft {
        first: "Badger".into(),
        ..draft(SCOUT)
    };
    assert!(issues(filtered).contains(&"That name is not allowed".to_owned()));

    // A skill beyond its cap names the skill.
    let skills = Draft {
        skills: vec![(0, 3)],
        ..draft(SCOUT)
    };
    assert!(issues(skills).contains(&"text 20 has 3 ranks, the most at level 1 is 2".to_owned()));

    // Feats name what they need (a feat by its talk-table name), and the
    // level they cannot reach.
    let chain = Draft {
        feats: vec![5],
        ..draft(SOLDIER)
    };
    assert!(issues(chain).contains(&"text 11 cannot be taken: needs text 1".to_owned()));
    let advanced = Draft {
        feats: vec![1],
        ..draft(SOLDIER)
    };
    assert!(
        issues(advanced).contains(&"text 3 cannot be taken: needs character level 2".to_owned())
    );

    // A class that is not offered at creation.
    let jedi = Draft {
        class: Some(3),
        ..draft(SCOUT)
    };
    assert!(issues(jedi).contains(&"text 103 cannot be chosen at creation".to_owned()));

    // The same texts reach the view.
    let v = data.view(&Draft {
        abilities: Some([7, 8, 8, 8, 8, 8]),
        ..draft(SCOUT)
    });
    assert!(
        texts(v.get("issues").unwrap()).contains(&"Strength 7 is below the minimum 8".to_owned())
    );
    assert_eq!(
        v.get("point_buy")
            .unwrap()
            .get("in_range")
            .unwrap()
            .as_bool(),
        Some(false)
    );
}

#[test]
fn the_args_are_the_pc_option_strings() {
    let d = Draft {
        class: Some(2),
        gender: Some(0),
        portrait: Some(4),
        abilities: Some([10, 14, 10, 16, 12, 12]),
        skills: vec![(1, 4), (0, 2)],
        feats: vec![0, 5],
        first: "Ana".into(),
        last: "Vel".into(),
    };
    let a = d.args();
    assert_eq!(a.pc_class, ["2"]);
    assert_eq!(a.pc_gender, "0");
    assert_eq!(a.pc_portrait, "4");
    assert_eq!(a.pc_abilities, "10,14,10,16,12,12");
    assert_eq!(a.pc_skill, ["1:4", "0:2"]);
    assert_eq!(a.pc_feat, ["0", "5"]);
    assert_eq!(a.pc_name, "Ana:Vel");
    assert!(a.pc_creation);

    // A draft that sets nothing leaves everything empty; a first name alone
    // is `First`.
    let empty = Draft::default().args();
    assert!(empty.pc_class.is_empty() && empty.pc_skill.is_empty() && empty.pc_feat.is_empty());
    assert!(empty.pc_gender.is_empty() && empty.pc_portrait.is_empty());
    assert!(empty.pc_abilities.is_empty() && empty.pc_name.is_empty());
    assert_eq!(
        Draft {
            first: "Ana".into(),
            ..Draft::default()
        }
        .args()
        .pc_name,
        "Ana"
    );

    // The strings build the spec the draft is (what `module.gd` sets on the
    // world), so the header of the run equals `creation_header`. The skills
    // are `row:ranks`, the form `--pc-skill` takes.
    let mut spec = cotoroid_godot::session::player_spec_from_options(
        &a.pc_class,
        &a.pc_gender,
        "",
        &a.pc_abilities,
    )
    .unwrap()
    .with_creation_args(Some(&a.pc_name), Some(&a.pc_portrait), &a.pc_feat)
    .unwrap();
    spec.skills = a
        .pc_skill
        .iter()
        .map(|s| {
            let (row, ranks) = s.split_once(':').unwrap();
            (row.parse().unwrap(), ranks.parse().unwrap())
        })
        .collect();
    spec.creation = a.pc_creation;
    assert_eq!(spec.header(), d.spec().header());
}

#[test]
fn the_header_is_the_specs_and_marks_creation() {
    let d = draft(SCOUT);
    let header = d.spec().header();
    assert!(header.contains("\"creation\":true"), "{header}");
    assert!(header.contains("\"name\""), "{header}");
    // The same draft, the same header; another name, another header.
    assert_eq!(header, draft(SCOUT).spec().header());
    let other = Draft {
        first: "Bo".into(),
        ..d
    };
    assert_ne!(header, other.spec().header());
}

#[test]
fn random_names_are_seeded_short_and_pass_the_filter() {
    let (_dir, _m, data) = data();
    let a = data.random_name(0, 7);
    assert_eq!(
        a,
        data.random_name(0, 7),
        "the same seed gives the same name"
    );
    let mut seen = std::collections::BTreeSet::new();
    for seed in -20..40 {
        for gender in [0, 1] {
            let (first, last) = data.random_name(gender, seed);
            assert!(!first.is_empty() && !last.is_empty());
            assert!(first.chars().count() <= RANDOM_NAME_LETTERS, "{first}");
            assert!(last.chars().count() <= RANDOM_NAME_LETTERS, "{last}");
            assert!(!first.to_lowercase().contains("bad") && !last.to_lowercase().contains("bad"));
            seen.insert(first);
        }
    }
    assert!(seen.len() > 10, "different seeds give different names");

    // No name tables: both parts are empty.
    let (_dir, _m, none) = data_with(false, true);
    assert_eq!(none.random_name(1, 3), (String::new(), String::new()));
}

#[test]
fn the_preview_body_is_the_clothes_variant_with_its_head() {
    let (_dir, _m, data) = data();
    let body = data.body(0);
    assert!(body.ok);
    // The clothes' base item has body letter `b`, texture variation 3.
    assert_eq!(body.model, "body_a_b");
    assert_eq!(body.texture, "tex_b03");
    assert_eq!(body.fallback_model, "body_a");
    // `normalhead` 1 is the second row of `heads.2da`.
    assert_eq!(body.head, "head_normal");
    // No normal head: the backup one.
    let other = data.body(1);
    assert!(other.ok);
    assert_eq!(other.head, "head_backup");
    assert_eq!(other.model, "body_f_b");

    // Not a split body, and no such row.
    assert!(!data.body(2).ok);
    assert_eq!(
        data.body(99),
        cotoroid_godot::creation::PreviewBody::default()
    );
    assert_eq!(
        data.body(-1),
        cotoroid_godot::creation::PreviewBody::default()
    );

    // Without the clothes template the body is the undressed one.
    let (_dir, _m, naked) = data_with(true, false);
    let body = naked.body(0);
    assert_eq!(body.model, "body_a");
    assert_eq!(body.texture, "tex_a01");

    // The rows the portraits offer.
    assert_eq!(data.player_appearance_rows(), [0, 1]);

    // (Effects board) Every row that gives a body, with the player's marked.
    let list = data.appearance_list();
    assert!(!list.is_empty());
    for e in &list {
        assert!(e.body.ok, "{e:?}");
        assert_eq!(e.body, data.template_body(e.row, None, 50));
    }
    assert!(list.iter().any(|e| e.row == 0 && e.player));
    assert!(list.windows(2).all(|w| w[0].row < w[1].row));
}

#[test]
fn a_creation_load_refuses_an_illegal_spec_with_the_issues() {
    let (_dir, m, _data) = data();
    let legal = draft(SCOUT).spec();
    assert!(legal.creation);
    refuse_illegal(&m, &legal).unwrap();

    let illegal = Draft {
        abilities: Some([18, 18, 18, 8, 8, 8]),
        first: String::new(),
        last: String::new(),
        ..draft(SCOUT)
    }
    .spec();
    let e = refuse_illegal(&m, &illegal).unwrap_err();
    assert!(e.0.contains("The abilities cost"), "{e}");
    assert!(e.0.contains("; "), "the issues are joined: {e}");
}

#[test]
fn a_wrong_draft_never_panics() {
    let (_dir, _m, data) = data();
    let drafts = [
        Draft {
            class: Some(99),
            ..Draft::default()
        },
        Draft {
            gender: Some(7),
            ..Draft::default()
        },
        Draft {
            portrait: Some(500),
            ..draft(SCOUT)
        },
        Draft {
            skills: vec![(500, 3), (-1, -4)],
            feats: vec![-3, 900],
            ..draft(SCOUT)
        },
        Draft {
            abilities: Some([i32::MIN, i32::MAX, 0, 0, 0, 0]),
            ..draft(SCOUT)
        },
    ];
    for d in drafts {
        let v = data.view(&d);
        assert_eq!(v.get("ok").unwrap().as_bool(), Some(true));
        let _ = data.check(&d.spec());
    }
}
