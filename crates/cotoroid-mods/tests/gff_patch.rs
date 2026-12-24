// SPDX-License-Identifier: GPL-3.0-or-later

//! `[GFFList]` patching (`patcher::gff_patch`): synthetic GFFs only, no game
//! content. Most tests drive the patcher through the real ini reader so the
//! modifier trees have the shapes K1CP uses.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::gff::{FileType, Gff, LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_mods::apply::{ActiveMod, ModStatus, resolve};
use cotoroid_mods::detect::detect;
use cotoroid_mods::patcher::gff_patch::apply_gff;
use cotoroid_mods::patcher::memory::Memory2daValue;
use cotoroid_mods::patcher::model::{
    FieldValue, GffConstant, GffFieldType, GffModifier, GffMods, GffPath, LocStringDelta,
    PatchTarget,
};
use cotoroid_mods::patcher::reader::read_config_bytes;
use cotoroid_mods::patcher::{LogLevel, PatchError, PatchLog, PatcherMemory};
use cotoroid_mods::reconcile::default_options;
use cotoroid_mods::vfs::{VirtualInstall, res_type_of};
use proptest::prelude::*;

// ---------------------------------------------------------------- helpers

fn ft(tag: &str) -> FileType {
    FileType::from_tag(tag).unwrap()
}

fn loc(strref: Option<u32>, subs: &[(u32, &str)]) -> Value {
    Value::LocString(LocString {
        strref,
        substrings: subs
            .iter()
            .map(|(id, t)| LocSubstring {
                id: *id,
                text: (*t).to_owned(),
            })
            .collect(),
    })
}

fn st(id: u32, fields: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(id);
    for (l, v) in fields {
        s.push(l, v);
    }
    s
}

fn mods_from_ini(ini: &str) -> GffMods {
    let cfg = read_config_bytes(ini.as_bytes());
    assert!(cfg.errors.is_empty(), "{:?}", cfg.errors);
    assert_eq!(cfg.gff.len(), 1);
    cfg.gff.into_iter().next().unwrap()
}

/// Runs `ini`'s only `[GFFList]` file against `gff` with fresh memory.
fn run(ini: &str, gff: &Gff) -> (Gff, PatcherMemory, PatchLog) {
    let mut memory = PatcherMemory::default();
    run_with(ini, gff, &mut memory)
}

fn run_with(ini: &str, gff: &Gff, memory: &mut PatcherMemory) -> (Gff, PatcherMemory, PatchLog) {
    let mods = mods_from_ini(ini);
    let mut log = PatchLog::default();
    let bytes = apply_gff(&mods, &gff.to_bytes().unwrap(), memory, &mut log)
        .unwrap_or_else(|e| panic!("{e}"));
    (Gff::parse(&bytes).unwrap(), memory.clone(), log)
}

fn run_err(ini: &str, gff: &Gff) -> PatchError {
    let mods = mods_from_ini(ini);
    apply_gff(
        &mods,
        &gff.to_bytes().unwrap(),
        &mut PatcherMemory::default(),
        &mut PatchLog::default(),
    )
    .unwrap_err()
}

fn ini_for(body: &str) -> String {
    format!("[GFFList]\nF0=t.gff\n[t.gff]\n{body}")
}

fn log_errors(log: &PatchLog) -> Vec<&str> {
    log.entries
        .iter()
        .filter(|e| e.level == LogLevel::Error)
        .map(|e| e.message.as_str())
        .collect()
}

fn utc() -> Gff {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("Tag", Value::ExoString("old".into()));
    g.root.push("Template", Value::ResRef(ResRef::new("n_old")));
    g.root.push("HP", Value::Short(5));
    g.root.push("Level", Value::Byte(1));
    g.root.push("Factor", Value::Float(1.0));
    g
}

// ---------------------------------------------------------------- modify

#[test]
fn every_field_type_can_be_modified() {
    let mut g = Gff::new(ft("UTC "));
    for (l, v) in [
        ("b", Value::Byte(1)),
        ("c", Value::Char(-1)),
        ("w", Value::Word(1)),
        ("s", Value::Short(-1)),
        ("d", Value::Dword(1)),
        ("i", Value::Int(-1)),
        ("q", Value::Dword64(1)),
        ("l", Value::Int64(-1)),
        ("f", Value::Float(1.0)),
        ("o", Value::Double(1.0)),
        ("e", Value::ExoString("x".into())),
        ("r", Value::ResRef(ResRef::new("x"))),
        ("v", Value::Vector([0.0; 3])),
        ("n", Value::Orientation([0.0; 4])),
        ("z", Value::StrRef(0)),
        ("y", Value::Void(vec![1])),
    ] {
        g.root.push(l, v);
    }
    let (out, _, log) = run(
        &ini_for(
            "b=200\nc=-5\nw=65535\ns=-300\nd=4000000000\ni=-70000\nq=9\nl=-9000000000\nf=2.5\no=0,25\n\
             e=Hello<#LF#>World\nr=n_new\nv=1|2|3\nn=0|0|1|0\nz=-1\n",
        ),
        &g,
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    let r = &out.root;
    assert_eq!(r.get_byte("b"), Some(200));
    assert_eq!(r.get_char("c"), Some(-5));
    assert_eq!(r.get_word("w"), Some(65535));
    assert_eq!(r.get_short("s"), Some(-300));
    assert_eq!(r.get_dword("d"), Some(4_000_000_000));
    assert_eq!(r.get_int("i"), Some(-70000));
    assert_eq!(r.get_dword64("q"), Some(9));
    assert_eq!(r.get_int64("l"), Some(-9_000_000_000));
    assert_eq!(r.get_float("f"), Some(2.5));
    assert_eq!(r.get_double("o"), Some(0.25));
    assert_eq!(r.get_string("e"), Some("Hello\nWorld"));
    assert_eq!(r.get_resref("r").unwrap().as_str(), "n_new");
    assert_eq!(r.get_vector("v"), Some([1.0, 2.0, 3.0]));
    assert_eq!(r.get_orientation("n"), Some([0.0, 0.0, 1.0, 0.0]));
    assert_eq!(r.get_strref("z"), Some(u32::MAX));
    // A VOID field is not reachable from ini text; it is left alone.
    assert_eq!(r.get_void("y"), Some(&[1u8][..]));
}

#[test]
fn a_void_field_takes_a_binary_constant() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("y", Value::Void(vec![1]));
    let mods = GffMods {
        target: PatchTarget::new("t.utc", false, "Override"),
        modifiers: vec![GffModifier::ModifyField {
            identifier: "t".into(),
            path: GffPath::parse("y"),
            value: FieldValue::Constant(GffConstant::Binary(vec![9, 8, 7])),
        }],
    };
    let out = apply_gff(
        &mods,
        &g.to_bytes().unwrap(),
        &mut PatcherMemory::default(),
        &mut PatchLog::default(),
    )
    .unwrap();
    assert_eq!(
        Gff::parse(&out).unwrap().root.get_void("y"),
        Some(&[9u8, 8, 7][..])
    );
}

#[test]
fn values_are_converted_to_the_fields_type() {
    let (out, _, log) = run(&ini_for("Tag=42\nTemplate=7\nFactor=3\nHP=2\n"), &utc());
    assert!(log_errors(&log).is_empty());
    // An integer into a string field becomes its text, into a resref too,
    // into a float field a float.
    assert_eq!(out.root.get_string("Tag"), Some("42"));
    assert_eq!(out.root.get_resref("Template").unwrap().as_str(), "7");
    assert_eq!(out.root.get_float("Factor"), Some(3.0));
    assert_eq!(out.root.get_short("HP"), Some(2));
}

#[test]
fn the_file_type_and_untouched_fields_survive_exactly() {
    let mut g = utc();
    g.root.push(
        "Items",
        Value::List(vec![st(
            3,
            vec![("ItemResRef", Value::ResRef(ResRef::new("g_i_x")))],
        )]),
    );
    g.root
        .push("Desc", loc(Some(7), &[(0, "Text"), (1, "Femme")]));
    g.root.push("Pos", Value::Vector([1.0, 2.0, 3.0]));
    let before = g.to_bytes().unwrap();
    let (out, _, _) = run(&ini_for("HP=9\n"), &g);
    assert_eq!(out.file_type, ft("UTC "));
    let mut expect = g.clone();
    expect.root.fields[2].value = Value::Short(9);
    assert_eq!(out, expect);
    assert_eq!(out.to_bytes().unwrap(), expect.to_bytes().unwrap());
    // No modifiers at all: the bytes come back unchanged.
    let mods = GffMods {
        target: PatchTarget::new("t.utc", false, "Override"),
        modifiers: vec![],
    };
    let same = apply_gff(
        &mods,
        &before,
        &mut PatcherMemory::default(),
        &mut PatchLog::default(),
    )
    .unwrap();
    assert_eq!(same, before);
}

#[test]
fn nested_paths_walk_structs_and_list_indexes() {
    let mut g = Gff::new(ft("DLG "));
    g.root.push(
        "EntryList",
        Value::List(vec![
            st(0, vec![("Speaker", Value::ExoString("a".into()))]),
            st(
                1,
                vec![
                    ("Speaker", Value::ExoString("b".into())),
                    (
                        "Inner",
                        Value::Struct(Box::new(st(0, vec![("N", Value::Int(1))]))),
                    ),
                    (
                        "RepliesList",
                        Value::List(vec![st(0, vec![("Index", Value::Dword(0))])]),
                    ),
                ],
            ),
        ]),
    );
    let (out, _, log) = run(
        &ini_for(
            "EntryList\\1\\Speaker=bob\nEntryList\\1\\Inner\\N=9\nEntryList/1/RepliesList/0/Index=4\n",
        ),
        &g,
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    let e = out.root.get_list("EntryList").unwrap();
    assert_eq!(e[0].get_string("Speaker"), Some("a"));
    assert_eq!(e[1].get_string("Speaker"), Some("bob"));
    assert_eq!(e[1].get_struct("Inner").unwrap().get_int("N"), Some(9));
    assert_eq!(
        e[1].get_list("RepliesList").unwrap()[0].get_dword("Index"),
        Some(4)
    );
}

// ---------------------------------------------------------------- locstrings

#[test]
fn locstring_strref_and_substrings_are_edited_in_place() {
    let mut g = Gff::new(ft("UTC "));
    g.root
        .push("FirstName", loc(Some(1), &[(0, "Old"), (2, "Vieux")]));
    g.root.push("LastName", loc(Some(2), &[]));
    g.root.push("Desc", loc(None, &[(0, "d")]));
    let mut memory = PatcherMemory::default();
    memory.memory_str.insert(4, 50_000);
    let (out, _, log) = run_with(
        &ini_for(
            "FirstName(strref)=StrRef4\nFirstName(lang0)=New\nFirstName(lang4)=Neu\nLastName(strref)=-1\n\
             LastName(lang1)=Her\nDesc(strref)=12\n",
        ),
        &g,
        &mut memory,
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    assert_eq!(
        out.root.get_locstring("FirstName").unwrap(),
        &LocString {
            strref: Some(50_000),
            substrings: vec![
                LocSubstring {
                    id: 0,
                    text: "New".into()
                },
                LocSubstring {
                    id: 2,
                    text: "Vieux".into()
                },
                LocSubstring {
                    id: 4,
                    text: "Neu".into()
                },
            ],
        }
    );
    let last = out.root.get_locstring("LastName").unwrap();
    assert_eq!(last.strref, None);
    assert_eq!(
        last.substrings,
        [LocSubstring {
            id: 1,
            text: "Her".into()
        }]
    );
    let desc = out.root.get_locstring("Desc").unwrap();
    assert_eq!(desc.strref, Some(12));
    assert_eq!(desc.substrings.len(), 1);
}

#[test]
fn a_locstring_can_be_added_with_a_token_strref() {
    let mut memory = PatcherMemory::default();
    memory.memory_str.insert(0, 777);
    let (out, _, _) = run_with(
        &ini_for(
            "AddField0=af\n[af]\nFieldType=ExoLocString\nLabel=Desc\nStrRef=StrRef0\nlang0=Hi<#LF#>there\nlang3=Salut\n",
        ),
        &utc(),
        &mut memory,
    );
    assert_eq!(
        out.root.get_locstring("Desc").unwrap(),
        &LocString {
            strref: Some(777),
            substrings: vec![
                LocSubstring {
                    id: 0,
                    text: "Hi\nthere".into()
                },
                LocSubstring {
                    id: 3,
                    text: "Salut".into()
                },
            ],
        }
    );
}

#[test]
fn a_plain_value_does_not_replace_a_locstring() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("Desc", loc(Some(1), &[]));
    assert!(matches!(
        run_err(&ini_for("Desc=text\n"), &g),
        PatchError::Apply(_)
    ));
}

// ---------------------------------------------------------------- AddField

#[test]
fn fields_are_added_at_the_root_and_in_nested_structs() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push(
        "Sub",
        Value::Struct(Box::new(st(0, vec![("A", Value::Byte(1))]))),
    );
    let ini = ini_for(
        "AddField0=a\nAddField1=b\nAddField2=c\nAddField3=d\nAddField4=e\nAddField5=f\n\
         [a]\nFieldType=Byte\nLabel=NewByte\nValue=7\n\
         [b]\nFieldType=ExoString\nLabel=Name\nPath=Sub\nValue=hello\n\
         [c]\nFieldType=ResRef\nLabel=Script\nValue=k_hen_x\n\
         [d]\nFieldType=Position\nLabel=Where\nValue=1|2,5|3\n\
         [e]\nFieldType=Orientation\nLabel=Facing\nValue=0|0|0|1\n\
         [f]\nFieldType=Float\nLabel=Scale\nValue=0.5\n",
    );
    let (out, _, log) = run(&ini, &g);
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    assert_eq!(out.root.get_byte("NewByte"), Some(7));
    assert_eq!(
        out.root.get_struct("Sub").unwrap().get_string("Name"),
        Some("hello")
    );
    assert_eq!(out.root.get_resref("Script").unwrap().as_str(), "k_hen_x");
    assert_eq!(out.root.get_vector("Where"), Some([1.0, 2.5, 3.0]));
    assert_eq!(
        out.root.get_orientation("Facing"),
        Some([0.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(out.root.get_float("Scale"), Some(0.5));
    // Existing fields keep their order and the new ones follow.
    let labels: Vec<_> = out.root.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Sub", "NewByte", "Script", "Where", "Facing", "Scale"]
    );
}

#[test]
fn adding_an_existing_label_replaces_it_in_place_whatever_its_type() {
    let (out, _, log) = run(
        &ini_for(
            "AddField0=a\nAddField1=b\n[a]\nFieldType=ExoString\nLabel=HP\nValue=lots\n[b]\nFieldType=Byte\nLabel=Tag\nValue=3\n",
        ),
        &utc(),
    );
    assert!(log_errors(&log).is_empty());
    assert_eq!(out.root.get_string("HP"), Some("lots"));
    assert_eq!(out.root.get_byte("Tag"), Some(3));
    assert_eq!(out.root.fields.len(), 5);
    assert_eq!(out.root.fields[2].label, "HP");
    // An existing list is replaced by the new empty one, as PyKotor does.
    let mut g = utc();
    g.root.push("Items", Value::List(vec![Struct::new(0)]));
    let (out, _, _) = run(
        &ini_for("AddField0=l\n[l]\nFieldType=List\nLabel=Items\n"),
        &g,
    );
    assert_eq!(out.root.get_list("Items").unwrap().len(), 0);
}

#[test]
fn a_labelled_struct_field_gets_its_nested_fields() {
    let (out, memory, log) = run(
        &ini_for(
            "AddField0=s\n\
             [s]\nFieldType=Struct\nLabel=Extra\nTypeId=5\nAddField0=n\nAddField1=deep\n2DAMEMORY2=!FieldPath\n\
             [n]\nFieldType=Int\nLabel=Count\nValue=3\n\
             [deep]\nFieldType=Struct\nLabel=Deeper\nTypeId=6\nAddField0=m\n\
             [m]\nFieldType=ExoString\nLabel=Name\nValue=x\n",
        ),
        &utc(),
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    let extra = out.root.get_struct("Extra").unwrap();
    assert_eq!(extra.id, 5);
    assert_eq!(extra.get_int("Count"), Some(3));
    let deeper = extra.get_struct("Deeper").unwrap();
    assert_eq!(deeper.id, 6);
    assert_eq!(deeper.get_string("Name"), Some("x"));
    assert_eq!(
        memory.memory_2da[&2],
        Memory2daValue::FieldPath(GffPath::parse("Extra"))
    );
}

// ---------------------------------------------------------------- AddStructToList

#[test]
fn a_struct_added_to_a_list_gets_its_children_and_stores_its_index() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push(
        "ItemList",
        Value::List(vec![
            st(0, vec![("InventoryRes", Value::ResRef(ResRef::new("a")))]),
            st(1, vec![("InventoryRes", Value::ResRef(ResRef::new("b")))]),
        ]),
    );
    let (out, memory, log) = run(
        &ini_for(
            "AddField0=item\nAddField1=item2\n\
             [item]\nFieldType=Struct\nPath=ItemList\nLabel=\nTypeId=ListIndex\n2DAMEMORY7=ListIndex\nAddField0=res\nAddField1=drop\n\
             [res]\nFieldType=ResRef\nLabel=InventoryRes\nValue=g_i_new\n\
             [drop]\nFieldType=Byte\nLabel=Dropable\nValue=1\n\
             [item2]\nFieldType=Struct\nPath=ItemList\nLabel=\nTypeId=9\n2DAMEMORY8=ListIndex\nAddField0=res2\n\
             [res2]\nFieldType=ResRef\nLabel=InventoryRes\nValue=g_i_two\n",
        ),
        &g,
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    let items = out.root.get_list("ItemList").unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[2].id, 2, "ListIndex is the index the struct got");
    assert_eq!(
        items[2].get_resref("InventoryRes").unwrap().as_str(),
        "g_i_new"
    );
    assert_eq!(items[2].get_byte("Dropable"), Some(1));
    assert_eq!(items[3].id, 9);
    assert_eq!(
        items[3].get_resref("InventoryRes").unwrap().as_str(),
        "g_i_two"
    );
    assert_eq!(items[0].get_resref("InventoryRes").unwrap().as_str(), "a");
    assert_eq!(memory.memory_2da[&7], Memory2daValue::Text("2".into()));
    assert_eq!(memory.memory_2da[&8], Memory2daValue::Text("3".into()));
}

#[test]
fn a_new_list_field_can_be_filled_with_structs_in_the_same_section() {
    let (out, _, log) = run(
        &ini_for(
            "AddField0=l\n\
             [l]\nFieldType=List\nLabel=Skills\nAddField0=s0\nAddField1=s1\n\
             [s0]\nFieldType=Struct\nLabel=\nTypeId=0\nAddField0=r0\n\
             [s1]\nFieldType=Struct\nLabel=\nTypeId=0\nAddField0=r1\n\
             [r0]\nFieldType=Byte\nLabel=Rank\nValue=1\n\
             [r1]\nFieldType=Byte\nLabel=Rank\nValue=2\n",
        ),
        &utc(),
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    let skills = out.root.get_list("Skills").unwrap();
    assert_eq!(skills.len(), 2);
    assert_eq!(skills[0].get_byte("Rank"), Some(1));
    assert_eq!(skills[1].get_byte("Rank"), Some(2));
}

#[test]
fn a_dlg_shaped_tree_gets_entries_replies_and_links() {
    let mut g = Gff::new(ft("DLG "));
    g.root.push(
        "EntryList",
        Value::List(vec![
            st(
                0,
                vec![
                    ("Speaker", Value::ExoString("old".into())),
                    ("Text", loc(Some(1), &[])),
                    (
                        "RepliesList",
                        Value::List(vec![st(
                            0,
                            vec![
                                ("Index", Value::Dword(0)),
                                ("Active", Value::ResRef(ResRef::new(""))),
                            ],
                        )]),
                    ),
                ],
            ),
            st(0, vec![("Speaker", Value::ExoString("old2".into()))]),
        ]),
    );
    g.root.push(
        "ReplyList",
        Value::List(vec![st(0, vec![("Text", loc(Some(2), &[]))])]),
    );
    let ini = ini_for(
        "AddField0=reply\nAddField1=entry\nEntryList\\1\\Speaker=edited\n\
         [reply]\nFieldType=Struct\nPath=ReplyList\nLabel=\nTypeId=ListIndex\n2DAMEMORY1=ListIndex\nAddField0=rtext\n\
         [rtext]\nFieldType=ExoLocString\nLabel=Text\nStrRef=2DAMEMORY1\n\
         [entry]\nFieldType=Struct\nPath=EntryList\nLabel=\nTypeId=ListIndex\n2DAMEMORY2=ListIndex\nAddField0=etext\nAddField1=replies\n\
         [etext]\nFieldType=ExoLocString\nLabel=Text\nStrRef=-1\nlang0=Hello there\n\
         [replies]\nFieldType=List\nLabel=RepliesList\nAddField0=link0\nAddField1=link1\n\
         [link0]\nFieldType=Struct\nLabel=\nTypeId=0\nAddField0=idx0\nAddField1=act0\n\
         [idx0]\nFieldType=Dword\nLabel=Index\nValue=2DAMEMORY1\n\
         [act0]\nFieldType=ResRef\nLabel=Active\nValue=k_cond\n\
         [link1]\nFieldType=Struct\nLabel=\nTypeId=0\nAddField0=idx1\n\
         [idx1]\nFieldType=Dword\nLabel=Index\nValue=0\n",
    );
    // The first line of the file section is an AddField, then a plain modify.
    let (out, memory, log) = run(&ini, &g);
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));

    let replies = out.root.get_list("ReplyList").unwrap();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1].id, 1);
    assert_eq!(replies[1].get_locstring("Text").unwrap().strref, Some(1));
    assert_eq!(memory.memory_2da[&1], Memory2daValue::Text("1".into()));

    let entries = out.root.get_list("EntryList").unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[1].get_string("Speaker"), Some("edited"));
    let e = &entries[2];
    assert_eq!(e.id, 2);
    assert_eq!(
        e.get_locstring("Text").unwrap(),
        &LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "Hello there".into()
            }],
        }
    );
    let links = e.get_list("RepliesList").unwrap();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].get_dword("Index"), Some(1));
    assert_eq!(links[0].get_resref("Active").unwrap().as_str(), "k_cond");
    assert_eq!(links[1].get_dword("Index"), Some(0));
    // The untouched entry kept its own link.
    assert_eq!(entries[0].get_list("RepliesList").unwrap().len(), 1);
    assert_eq!(memory.memory_2da[&2], Memory2daValue::Text("2".into()));
}

#[test]
fn deep_modify_after_add_reaches_the_new_nested_struct() {
    // The new entry is addressed through the index stored in 2DAMEMORY.
    let mut g = Gff::new(ft("DLG "));
    g.root.push("EntryList", Value::List(vec![Struct::new(0)]));
    let ini = ini_for(
        "AddField0=entry\n\
         [entry]\nFieldType=Struct\nPath=EntryList\nLabel=\nTypeId=ListIndex\n2DAMEMORY1=ListIndex\nAddField0=sp\n\
         [sp]\nFieldType=ExoString\nLabel=Speaker\nValue=x\n2DAMEMORY2=!FieldPath\n",
    );
    let (out, memory, _) = run(&ini, &g);
    assert_eq!(
        memory.memory_2da[&2],
        Memory2daValue::FieldPath(GffPath::parse("EntryList\\1\\Speaker"))
    );
    assert_eq!(
        out.root.get_list("EntryList").unwrap()[1].get_string("Speaker"),
        Some("x")
    );
}

#[test]
fn a_git_shaped_list_add_with_geometry_vertices() {
    let mut g = Gff::new(ft("GIT "));
    g.root.push(
        "Creature List",
        Value::List(vec![st(
            4,
            vec![("TemplateResRef", Value::ResRef(ResRef::new("n_a")))],
        )]),
    );
    g.root.push("WaypointList", Value::List(vec![]));
    g.root.push(
        "TriggerList",
        Value::List(vec![st(1, vec![("Tag", Value::ExoString("t0".into()))])]),
    );
    let ini = ini_for(
        "AddField0=cr\nAddField1=wp\nAddField2=trig\n\
         [cr]\nFieldType=Struct\nPath=Creature List\nLabel=\nTypeId=4\nAddField0=tpl\nAddField1=px\nAddField2=py\n\
         [tpl]\nFieldType=ResRef\nLabel=TemplateResRef\nValue=n_new\n\
         [px]\nFieldType=Float\nLabel=XPosition\nValue=10.5\n\
         [py]\nFieldType=Float\nLabel=YPosition\nValue=-2\n\
         [wp]\nFieldType=Struct\nPath=WaypointList\nLabel=\nTypeId=5\n2DAMEMORY3=ListIndex\nAddField0=wtag\n\
         [wtag]\nFieldType=ExoString\nLabel=Tag\nValue=wp_new\n\
         [trig]\nFieldType=Struct\nPath=TriggerList\nLabel=\nTypeId=1\nAddField0=ttag\nAddField1=geom\n\
         [ttag]\nFieldType=ExoString\nLabel=Tag\nValue=tr_new\n\
         [geom]\nFieldType=List\nLabel=Geometry\nAddField0=v0\nAddField1=v1\nAddField2=v2\n\
         [v0]\nFieldType=Struct\nLabel=\nTypeId=1\nAddField0=v0x\nAddField1=v0y\nAddField2=v0z\n\
         [v0x]\nFieldType=Float\nLabel=PointX\nValue=0\n[v0y]\nFieldType=Float\nLabel=PointY\nValue=0\n[v0z]\nFieldType=Float\nLabel=PointZ\nValue=0\n\
         [v1]\nFieldType=Struct\nLabel=\nTypeId=1\nAddField0=v1x\nAddField1=v1y\nAddField2=v1z\n\
         [v1x]\nFieldType=Float\nLabel=PointX\nValue=4\n[v1y]\nFieldType=Float\nLabel=PointY\nValue=0\n[v1z]\nFieldType=Float\nLabel=PointZ\nValue=0\n\
         [v2]\nFieldType=Struct\nLabel=\nTypeId=1\nAddField0=v2x\nAddField1=v2y\nAddField2=v2z\n\
         [v2x]\nFieldType=Float\nLabel=PointX\nValue=4\n[v2y]\nFieldType=Float\nLabel=PointY\nValue=4\n[v2z]\nFieldType=Float\nLabel=PointZ\nValue=1.5\n",
    );
    let (out, memory, log) = run(&ini, &g);
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    let creatures = out.root.get_list("Creature List").unwrap();
    assert_eq!(creatures.len(), 2);
    assert_eq!(creatures[1].id, 4);
    assert_eq!(
        creatures[1].get_resref("TemplateResRef").unwrap().as_str(),
        "n_new"
    );
    assert_eq!(creatures[1].get_float("XPosition"), Some(10.5));
    assert_eq!(creatures[1].get_float("YPosition"), Some(-2.0));
    let wps = out.root.get_list("WaypointList").unwrap();
    assert_eq!(wps.len(), 1);
    assert_eq!(wps[0].id, 5);
    assert_eq!(memory.memory_2da[&3], Memory2daValue::Text("0".into()));
    let trigs = out.root.get_list("TriggerList").unwrap();
    assert_eq!(trigs.len(), 2);
    assert_eq!(trigs[0].get_string("Tag"), Some("t0"));
    assert!(trigs[0].get_list("Geometry").is_none());
    assert_eq!(trigs[1].get_string("Tag"), Some("tr_new"));
    let geom = trigs[1].get_list("Geometry").unwrap();
    assert_eq!(geom.len(), 3);
    assert_eq!(geom[2].get_float("PointX"), Some(4.0));
    assert_eq!(geom[2].get_float("PointY"), Some(4.0));
    assert_eq!(geom[2].get_float("PointZ"), Some(1.5));
    assert_eq!(geom[1].get_float("PointX"), Some(4.0));
    assert_eq!(geom[0].get_float("PointX"), Some(0.0));
    // Everything still round-trips.
    assert_eq!(Gff::parse(&out.to_bytes().unwrap()).unwrap(), out);
}

// ---------------------------------------------------------------- tokens

#[test]
fn tokens_feed_values_and_field_paths_are_stored_and_read() {
    let mut g = utc();
    g.root.push("Other", Value::Int(0));
    let mut memory = PatcherMemory::default();
    memory
        .memory_2da
        .insert(1, Memory2daValue::Text("17".into()));
    memory
        .memory_2da
        .insert(2, Memory2daValue::Text("n_tok".into()));
    memory.memory_str.insert(5, 123_456);
    let (out, memory, log) = run_with(
        &ini_for(
            "HP=2DAMEMORY1\nTag=2DAMEMORY2\nTemplate=2DAMEMORY2\nOther=StrRef5\n2DAMEMORY3=!FieldPath\n\
             AddField0=a\nAddField1=b\n\
             [a]\nFieldType=Dword\nLabel=FromStr\nValue=StrRef5\n\
             [b]\nFieldType=ExoString\nLabel=Copy\nValue=2DAMEMORY2\n2DAMEMORY4=!FieldPath\n",
        ),
        &g,
        &mut memory,
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    assert_eq!(out.root.get_short("HP"), Some(17));
    assert_eq!(out.root.get_int("Other"), Some(123_456));
    assert_eq!(out.root.get_string("Tag"), Some("n_tok"));
    assert_eq!(out.root.get_resref("Template").unwrap().as_str(), "n_tok");
    assert_eq!(out.root.get_dword("FromStr"), Some(123_456));
    assert_eq!(out.root.get_string("Copy"), Some("n_tok"));
    // A file-level !FieldPath stores the (empty) root path.
    assert_eq!(
        memory.memory_2da[&3],
        Memory2daValue::FieldPath(GffPath::default())
    );
    assert_eq!(
        memory.memory_2da[&4],
        Memory2daValue::FieldPath(GffPath::parse("Copy"))
    );
}

#[test]
fn a_stored_field_path_copies_that_fields_value() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("Src", Value::Int(41));
    g.root.push("Dst", Value::Int(0));
    g.root.push("Name", Value::ExoString("copy me".into()));
    g.root.push("Label", loc(Some(9), &[(0, "txt")]));
    g.root.push("Label2", loc(None, &[]));
    let mut memory = PatcherMemory::default();
    memory
        .memory_2da
        .insert(1, Memory2daValue::FieldPath(GffPath::parse("Src")));
    memory
        .memory_2da
        .insert(2, Memory2daValue::FieldPath(GffPath::parse("Name")));
    memory
        .memory_2da
        .insert(3, Memory2daValue::FieldPath(GffPath::parse("Label")));
    let (out, _, log) = run_with(
        &ini_for(
            "Dst=2DAMEMORY1\nAddField0=a\nAddField1=b\nLabel2=2DAMEMORY3\n[a]\nFieldType=ExoString\nLabel=Name2\nValue=2DAMEMORY2\n[b]\nFieldType=ExoString\nLabel=Name3\nValue=2DAMEMORY1\n",
        ),
        &g,
        &mut memory,
    );
    assert!(log_errors(&log).is_empty(), "{:?}", log_errors(&log));
    assert_eq!(out.root.get_int("Dst"), Some(41));
    assert_eq!(out.root.get_string("Name2"), Some("copy me"));
    // An integer field's value used as a string.
    assert_eq!(out.root.get_string("Name3"), Some("41"));
    // A locstring is copied whole (PyKotor cannot).
    assert_eq!(
        out.root.get_locstring("Label2"),
        out.root.get_locstring("Label")
    );
}

#[test]
fn memory_assignments_copy_values_into_fields_pointed_to() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("A", Value::Int(1));
    g.root.push("B", Value::Int(2));
    g.root.push("C", Value::ExoString("c".into()));
    let mut memory = PatcherMemory::default();
    memory
        .memory_2da
        .insert(1, Memory2daValue::FieldPath(GffPath::parse("A")));
    memory
        .memory_2da
        .insert(2, Memory2daValue::FieldPath(GffPath::parse("B")));
    memory
        .memory_2da
        .insert(3, Memory2daValue::Text("99".into()));
    let (out, memory, log) = run_with(
        &ini_for("2DAMEMORY1=2DAMEMORY2\n2DAMEMORY2=2DAMEMORY3\n2DAMEMORY8=2DAMEMORY3\n"),
        &g,
        &mut memory,
    );
    assert!(log_errors(&log).is_empty());
    assert_eq!(out.root.get_int("A"), Some(2));
    assert_eq!(out.root.get_int("B"), Some(99));
    // The left side held no field path: plain token copy.
    assert_eq!(memory.memory_2da[&8], Memory2daValue::Text("99".into()));
    // Types of two fields must agree.
    let mut m2 = PatcherMemory::default();
    m2.memory_2da
        .insert(1, Memory2daValue::FieldPath(GffPath::parse("A")));
    m2.memory_2da
        .insert(2, Memory2daValue::FieldPath(GffPath::parse("C")));
    let mods = mods_from_ini(&ini_for("2DAMEMORY1=2DAMEMORY2\n"));
    let r = apply_gff(
        &mods,
        &g.to_bytes().unwrap(),
        &mut m2,
        &mut PatchLog::default(),
    );
    assert!(matches!(r, Err(PatchError::Apply(_))), "{r:?}");
}

// ---------------------------------------------------------------- errors

#[test]
fn undefined_tokens_and_bad_values_fail_the_file() {
    let g = utc();
    assert!(matches!(
        run_err(&ini_for("HP=2DAMEMORY9\n"), &g),
        PatchError::UndefinedToken(t) if t == "2DAMEMORY9"
    ));
    assert!(matches!(
        run_err(&ini_for("HP=StrRef2\n"), &g),
        PatchError::UndefinedToken(_)
    ));
    // A missing field is a hard error (PyKotor raises KeyError).
    assert!(matches!(
        run_err(&ini_for("Nope=1\n"), &g),
        PatchError::Apply(_)
    ));
    // Type mismatches and out-of-range numbers.
    assert!(matches!(
        run_err(&ini_for("Level=300\n"), &g),
        PatchError::Apply(_)
    ));
    assert!(matches!(
        run_err(&ini_for("Level=word\n"), &g),
        PatchError::Apply(_)
    ));
    assert!(matches!(
        run_err(&ini_for("HP=1,5\n"), &g),
        PatchError::Apply(_)
    ));
    assert!(matches!(
        run_err(&ini_for("Factor=1|2|3\n"), &g),
        PatchError::Apply(_)
    ));
    assert!(matches!(
        run_err(&ini_for("Template=this_resref_is_much_too_long\n"), &g),
        PatchError::Apply(_)
    ));
    // A non-numeric list index.
    let mut d = Gff::new(ft("DLG "));
    d.root.push("L", Value::List(vec![Struct::new(0)]));
    assert!(matches!(
        run_err(&ini_for("L\\x\\Y=1\n"), &d),
        PatchError::Apply(_)
    ));
}

#[test]
fn right_side_undefined_and_unreadable_files_fail() {
    let mods = mods_from_ini(&ini_for("2DAMEMORY1=2DAMEMORY2\n"));
    let r = apply_gff(
        &mods,
        &utc().to_bytes().unwrap(),
        &mut PatcherMemory::default(),
        &mut PatchLog::default(),
    );
    assert!(matches!(r, Err(PatchError::Apply(_))), "{r:?}");
    let r = apply_gff(
        &mods,
        b"not a gff",
        &mut PatcherMemory::default(),
        &mut PatchLog::default(),
    );
    assert!(matches!(r, Err(PatchError::Parse { .. })), "{r:?}");
}

#[test]
fn paths_that_miss_are_logged_and_skipped_like_pykotor() {
    let mut g = utc();
    g.root.push("Items", Value::List(vec![Struct::new(0)]));
    let (out, _, log) = run(
        &ini_for(
            "Nowhere\\Tag=x\nItems\\5\\Tag=x\nTag=kept\n\
             AddField0=a\nAddField1=b\nAddField2=c\n\
             [a]\nFieldType=Byte\nLabel=X\nPath=Missing\nValue=1\n\
             [b]\nFieldType=Struct\nPath=Tag\nLabel=\nTypeId=0\n\
             [c]\nFieldType=Struct\nLabel=\nTypeId=0\n",
        ),
        &g,
    );
    // Five logged errors, the file is still produced and the good line applied.
    let errs = log_errors(&log);
    assert_eq!(errs.len(), 5, "{errs:?}");
    assert!(errs[0].contains("Nowhere"));
    assert!(errs[2].contains("Missing"));
    assert!(errs[3].contains("Unable to add struct to list"));
    assert!(errs[4].contains("[t.gff]") || errs[4].contains("Unable to add struct"));
    assert_eq!(out.root.get_string("Tag"), Some("kept"));
    assert_eq!(out.root.get_list("Items").unwrap().len(), 1);
    assert!(out.root.get("X").is_none());
}

#[test]
fn a_failing_child_path_does_not_stop_later_modifiers() {
    let (out, _, log) = run(
        &ini_for(
            "AddField0=l\nHP=9\n\
             [l]\nFieldType=Struct\nPath=NoList\nLabel=\nTypeId=0\nAddField0=x\n\
             [x]\nFieldType=Byte\nLabel=X\nValue=1\n",
        ),
        &utc(),
    );
    assert_eq!(log_errors(&log).len(), 1);
    assert_eq!(out.root.get_short("HP"), Some(9));
}

// ---------------------------------------------------------------- model-level

fn target() -> PatchTarget {
    PatchTarget::new("t.gff", false, "Override")
}

#[test]
fn structs_added_with_a_direct_model_and_list_index_resolution() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("L", Value::List(vec![]));
    let child = |label: &str, v: i64| GffModifier::AddField {
        identifier: "c".into(),
        label: label.into(),
        field_type: GffFieldType::Int,
        value: FieldValue::Constant(GffConstant::Int(v)),
        path: GffPath(vec!["L".into(), GffPath::INDEX_IN_LIST.into()]),
        modifiers: vec![],
    };
    let add = |tok| GffModifier::AddStructToList {
        identifier: "s".into(),
        value: FieldValue::ListIndex,
        path: GffPath(vec!["L".into(), GffPath::INDEX_IN_LIST.into()]),
        index_to_token: Some(tok),
        modifiers: vec![child("N", 5), child("M", 6)],
    };
    let mods = GffMods {
        target: target(),
        modifiers: vec![
            add(0),
            add(1),
            // The stored index makes a later modifier reach the first struct.
            GffModifier::ModifyField {
                identifier: "m".into(),
                path: GffPath::parse("L\\0\\N"),
                value: FieldValue::Constant(GffConstant::Int(50)),
            },
        ],
    };
    let mut memory = PatcherMemory::default();
    let out = apply_gff(
        &mods,
        &g.to_bytes().unwrap(),
        &mut memory,
        &mut PatchLog::default(),
    )
    .unwrap();
    let out = Gff::parse(&out).unwrap();
    let l = out.root.get_list("L").unwrap();
    assert_eq!((l[0].id, l[1].id), (0, 1));
    assert_eq!(l[0].get_int("N"), Some(50));
    assert_eq!(l[1].get_int("N"), Some(5));
    assert_eq!(l[1].get_int("M"), Some(6));
    assert_eq!(memory.memory_2da[&1], Memory2daValue::Text("1".into()));
}

#[test]
fn a_locstring_delta_model_without_a_strref_keeps_the_old_one() {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("D", loc(Some(33), &[(0, "a")]));
    let mods = GffMods {
        target: target(),
        modifiers: vec![GffModifier::ModifyField {
            identifier: "m".into(),
            path: GffPath::parse("D"),
            value: FieldValue::Constant(GffConstant::LocString(LocStringDelta {
                stringref: None,
                substrings: vec![(0, "b".into())],
            })),
        }],
    };
    let out = apply_gff(
        &mods,
        &g.to_bytes().unwrap(),
        &mut PatcherMemory::default(),
        &mut PatchLog::default(),
    )
    .unwrap();
    let out = Gff::parse(&out).unwrap();
    assert_eq!(out.root.get_locstring("D").unwrap().strref, Some(33));
    assert_eq!(out.root.get_locstring("D").unwrap().substrings[0].text, "b");
}

// ---------------------------------------------------------------- engine

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn mod_with(entries: &[(&str, &str, Vec<u8>)]) -> Vec<u8> {
    let mut e = Erf::new(ErfKind::Mod);
    for (r, ext, d) in entries {
        e.push(
            ResRef16::new(r).unwrap(),
            res_type_of(ext).unwrap(),
            d.clone(),
        );
    }
    e.to_bytes().unwrap()
}

#[test]
fn the_apply_engine_patches_a_gff_inside_a_capsule() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    let mut tlk = Tlk::new(0);
    tlk.push(TlkRecord::with_text("zero").unwrap());
    write(&base.join("dialog.tlk"), tlk.to_bytes().unwrap());
    write(&base.join("Override/keep.txt"), b"x");

    let mut dlg = Gff::new(ft("DLG "));
    dlg.root.push(
        "EntryList",
        Value::List(vec![st(
            0,
            vec![("Speaker", Value::ExoString("old".into()))],
        )]),
    );
    let dlg_bytes = dlg.to_bytes().unwrap();
    write(
        &base.join("Modules/m01.mod"),
        mod_with(&[
            ("talk", "dlg", dlg_bytes),
            ("other", "dlg", b"opaque".to_vec()),
        ]),
    );

    let root = dir.path().join("mods/gffmod");
    write(
        &root.join("tslpatchdata/changes.ini"),
        "[GFFList]\nF0=talk.dlg\nReplace1=loose.utc\n\
         [talk.dlg]\n!Destination=Modules\\m01.mod\nEntryList\\0\\Speaker=new\nAddField0=entry\n\
         [entry]\nFieldType=Struct\nPath=EntryList\nLabel=\nTypeId=ListIndex\n2DAMEMORY1=ListIndex\nAddField0=sp\n\
         [sp]\nFieldType=ExoString\nLabel=Speaker\nValue=added\n\
         [loose.utc]\nTag=patched\n",
    );
    let mut utc = Gff::new(ft("UTC "));
    utc.root.push("Tag", Value::ExoString("from mod".into()));
    write(
        &root.join("tslpatchdata/loose.utc"),
        utc.to_bytes().unwrap(),
    );

    let d = detect(&root).unwrap();
    let am = ActiveMod {
        name: "gffmod".into(),
        sha256: "-".into(),
        root: Some(root.clone()),
        options: default_options(&d.options),
        detection: Some(d),
        strict_shadowing: false,
    };
    let mut vfs = VirtualInstall::open(&base, &dir.path().join("cache")).unwrap();
    let plan = resolve(&mut vfs, &[am]);
    let errs: Vec<_> = plan
        .mods
        .iter()
        .flat_map(|m| m.log.entries.iter())
        .filter(|e| e.level == LogLevel::Error)
        .map(|e| e.message.clone())
        .collect();
    assert_eq!(plan.mods[0].status, ModStatus::Applied, "{errs:?}");

    let patched = vfs
        .capsule_read("modules/m01.mod", "talk", res_type_of("dlg").unwrap())
        .unwrap()
        .unwrap();
    let g = Gff::parse(&patched).unwrap();
    assert_eq!(g.file_type, ft("DLG "));
    let entries = g.root.get_list("EntryList").unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].get_string("Speaker"), Some("new"));
    assert_eq!(entries[1].get_string("Speaker"), Some("added"));
    assert_eq!(entries[1].id, 1);
    // The other resource in the capsule is untouched.
    assert_eq!(
        vfs.capsule_read("modules/m01.mod", "other", res_type_of("dlg").unwrap())
            .unwrap()
            .unwrap(),
        b"opaque"
    );
    // A replacement entry patched the mod's own copy into Override.
    let loose = Gff::parse(&vfs.read("override/loose.utc").unwrap().unwrap()).unwrap();
    assert_eq!(loose.root.get_string("Tag"), Some("patched"));
}

// ---------------------------------------------------------------- proptest

fn small_gff() -> Gff {
    let mut g = Gff::new(ft("UTC "));
    g.root.push("A", Value::Int(1));
    g.root.push("S", Value::ExoString("s".into()));
    g.root.push("D", loc(Some(1), &[(0, "x")]));
    g.root.push(
        "L",
        Value::List(vec![
            st(
                0,
                vec![
                    ("A", Value::Int(2)),
                    ("B", Value::Struct(Box::new(Struct::new(1)))),
                ],
            ),
            Struct::new(1),
        ]),
    );
    g.root.push(
        "B",
        Value::Struct(Box::new(st(2, vec![("L", Value::List(vec![]))]))),
    );
    g
}

fn arb_path() -> impl Strategy<Value = GffPath> {
    proptest::collection::vec(
        prop_oneof![
            Just("A".to_owned()),
            Just("B".to_owned()),
            Just("D".to_owned()),
            Just("L".to_owned()),
            Just("S".to_owned()),
            Just("0".to_owned()),
            Just("1".to_owned()),
            Just("-1".to_owned()),
            Just("x".to_owned()),
            Just(GffPath::INDEX_IN_LIST.to_owned()),
        ],
        0..5,
    )
    .prop_map(GffPath)
}

fn arb_value() -> impl Strategy<Value = FieldValue> {
    prop_oneof![
        any::<i64>().prop_map(|i| FieldValue::Constant(GffConstant::Int(i))),
        (-5i64..5).prop_map(|i| FieldValue::Constant(GffConstant::Int(i))),
        any::<f64>().prop_map(|f| FieldValue::Constant(GffConstant::Float(f))),
        "[a-z0-9 ]{0,20}".prop_map(|s| FieldValue::Constant(GffConstant::String(s))),
        "[a-z0-9_]{0,20}".prop_map(|s| FieldValue::Constant(GffConstant::ResRef(s))),
        Just(FieldValue::Constant(GffConstant::Vector3([1.0, 2.0, 3.0]))),
        Just(FieldValue::Constant(GffConstant::Vector4([
            0.0, 0.0, 0.0, 1.0
        ]))),
        Just(FieldValue::Constant(GffConstant::Binary(vec![1, 2]))),
        Just(FieldValue::Constant(GffConstant::EmptyList)),
        (0u32..4).prop_map(|i| FieldValue::Constant(GffConstant::Struct(i))),
        Just(FieldValue::Constant(GffConstant::LocString(
            LocStringDelta {
                stringref: Some(Box::new(FieldValue::Constant(GffConstant::Int(5)))),
                substrings: vec![(0, "t".into()), (3, "u".into())],
            }
        ))),
        Just(FieldValue::ListIndex),
        (0u32..4).prop_map(FieldValue::Memory2da),
        (0u32..4).prop_map(FieldValue::StrRef),
    ]
}

fn arb_type() -> impl Strategy<Value = GffFieldType> {
    prop_oneof![
        Just(GffFieldType::Byte),
        Just(GffFieldType::Char),
        Just(GffFieldType::Word),
        Just(GffFieldType::Short),
        Just(GffFieldType::Dword),
        Just(GffFieldType::Int),
        Just(GffFieldType::Int64),
        Just(GffFieldType::Float),
        Just(GffFieldType::Double),
        Just(GffFieldType::ExoString),
        Just(GffFieldType::ResRef),
        Just(GffFieldType::ExoLocString),
        Just(GffFieldType::Position),
        Just(GffFieldType::Orientation),
        Just(GffFieldType::Struct),
        Just(GffFieldType::List),
        Just(GffFieldType::Binary),
    ]
}

fn arb_modifier() -> impl Strategy<Value = GffModifier> {
    let leaf = prop_oneof![
        (arb_path(), arb_value()).prop_map(|(path, value)| GffModifier::ModifyField {
            identifier: "m".into(),
            path,
            value,
        }),
        (arb_path(), 0u32..4, proptest::option::of(0u32..4)).prop_map(|(path, dst_token, src)| {
            GffModifier::Memory2da {
                identifier: "m".into(),
                path,
                dst_token,
                src_token: src,
            }
        }),
    ];
    leaf.prop_recursive(2, 12, 3, |inner| {
        prop_oneof![
            (
                "[A-Z]{0,20}",
                arb_type(),
                arb_value(),
                arb_path(),
                proptest::collection::vec(inner.clone(), 0..3)
            )
                .prop_map(|(label, field_type, value, path, modifiers)| {
                    GffModifier::AddField {
                        identifier: "a".into(),
                        label,
                        field_type,
                        value,
                        path,
                        modifiers,
                    }
                }),
            (
                arb_value(),
                arb_path(),
                proptest::option::of(0u32..4),
                proptest::collection::vec(inner, 0..3)
            )
                .prop_map(|(value, path, index_to_token, modifiers)| {
                    GffModifier::AddStructToList {
                        identifier: "s".into(),
                        value,
                        path,
                        index_to_token,
                        modifiers,
                    }
                }),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn arbitrary_modifier_sequences_never_panic(
        modifiers in proptest::collection::vec(arb_modifier(), 0..8),
        tokens in proptest::collection::vec((0u32..4, "[a-z0-9]{0,6}"), 0..3),
    ) {
        let g = small_gff();
        let mut memory = PatcherMemory::default();
        for (t, v) in tokens {
            memory.memory_2da.insert(t, Memory2daValue::Text(v));
            memory.memory_str.insert(t, 9);
        }
        let mods = GffMods { target: target(), modifiers };
        let mut log = PatchLog::default();
        if let Ok(bytes) = apply_gff(&mods, &g.to_bytes().unwrap(), &mut memory, &mut log) {
            // Whatever came out is a readable GFF of the same type.
            let back = Gff::parse(&bytes).unwrap();
            prop_assert_eq!(back.file_type, g.file_type);
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let mods = GffMods { target: target(), modifiers: vec![] };
        let _ = apply_gff(&mods, &bytes, &mut PatcherMemory::default(), &mut PatchLog::default());
    }
}
