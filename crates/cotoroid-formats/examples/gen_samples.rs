// SPDX-License-Identifier: GPL-3.0-or-later

//! Generate synthetic 2DA and GFF files.
//!
//! ```text
//! cargo run -p cotoroid-formats --example gen_samples -- samples <dir>
//! cargo run -p cotoroid-formats --example gen_samples -- seeds <fuzz-corpus-root>
//! ```
//!
//! * `samples` writes `*.gff` / `*.2da` files that exercise every field type
//!   and the edge cases the readers must decide on. They are inputs to the
//!   PyKotor cross-check (`tooling/crosscheck`) and are written outside the
//!   repository, under `private/logs/`.
//! * `seeds` writes the same models, plus deterministic single-byte
//!   mutations and truncations of them, as fuzz seed corpora into
//!   `<root>/gff/` and `<root>/twoda/`.
//!
//! Everything is built from code. No game content is read.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::erf::{Erf, ErfKind, LocalizedString};
use cotoroid_formats::gff::{FileType, Gff, LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_formats::text;
use cotoroid_formats::twoda::{TwoDa, TwoDaRow};

fn gff(tag: &str) -> Gff {
    Gff::new(FileType::from_tag(tag).expect("four-character tag"))
}

fn loc(strref: Option<u32>, subs: &[(u32, &str)]) -> Value {
    Value::LocString(LocString {
        strref,
        substrings: subs
            .iter()
            .map(|(id, t)| LocSubstring {
                id: *id,
                text: (*t).to_string(),
            })
            .collect(),
    })
}

/// `(file name, bytes)` for the GFF samples.
fn gff_samples() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Gff)> = Vec::new();

    // Every type PyKotor understands, with extreme values.
    let mut g = gff("GFF ");
    let mut inner = Struct::new(7);
    inner.push("Inner", Value::Int(-3));
    inner.push("Name", loc(Some(5), &[(0, "Inner name")]));
    let mut item = Struct::new(1);
    item.push("N", Value::Dword(77));
    let r = &mut g.root;
    r.push("Byte", Value::Byte(255));
    r.push("Char", Value::Char(-128));
    r.push("Word", Value::Word(65535));
    r.push("Short", Value::Short(-32768));
    r.push("Dword", Value::Dword(u32::MAX));
    r.push("Int", Value::Int(i32::MIN));
    r.push("Dword64", Value::Dword64(u64::MAX));
    r.push("Int64", Value::Int64(i64::MIN));
    r.push("Float", Value::Float(1.5));
    r.push("NegZero", Value::Float(-0.0));
    r.push("Inf", Value::Float(f32::INFINITY));
    r.push("QNaN", Value::Float(f32::from_bits(0x7FC0_0000)));
    r.push("Denormal", Value::Float(f32::from_bits(1)));
    r.push("Double", Value::Double(-2.25e300));
    r.push("DInf", Value::Double(f64::NEG_INFINITY));
    r.push("Str", Value::ExoString("plain ascii".into()));
    r.push("Empty", Value::ExoString(String::new()));
    r.push("ResRef", Value::ResRef(ResRef::new("some_res")));
    r.push("BlankRes", Value::ResRef(ResRef::new("")));
    r.push(
        "Loc",
        loc(Some(42), &[(0, "Hello"), (1, "Hey"), (6, "Hallo")]),
    );
    r.push("LocNone", loc(None, &[]));
    r.push("LocOnlyEn", loc(None, &[(0, "only")]));
    r.push("Void", Value::Void(vec![0, 1, 2, 255, 0]));
    r.push("VoidEmpty", Value::Void(Vec::new()));
    r.push("Struct", Value::Struct(Box::new(inner)));
    r.push("List", Value::List(vec![item, Struct::new(2)]));
    r.push("NoItems", Value::List(Vec::new()));
    r.push("Orient", Value::Orientation([0.5, -0.5, 0.25, 1.0]));
    r.push("Vector", Value::Vector([1.0, -2.0, 3.5]));
    out.push(("all_types".into(), g));

    // Struct ids and nesting.
    let mut g = gff("UTC ");
    g.root.id = 0;
    let mut level = Struct::new(0xFFFF_FFFF);
    level.push("Leaf", Value::Byte(1));
    for i in 0..10 {
        let mut up = Struct::new(i);
        up.push("Down", Value::Struct(Box::new(level)));
        up.push("Sib", Value::Word(u16::try_from(i).unwrap_or(0)));
        level = up;
    }
    g.root.push("Deep", Value::Struct(Box::new(level)));
    out.push(("nesting".into(), g));

    // Only one field in the root, and an empty root.
    let mut g = gff("UTI ");
    g.root.push("Only", Value::Byte(9));
    out.push(("single_field".into(), g));
    out.push(("empty_root".into(), gff("DLG ")));

    // --- cases where the readers may legitimately differ ---
    let mut g = gff("GFF ");
    g.root.push(
        "Quote",
        Value::ExoString("it\u{2019}s \u{201c}q\u{201d} caf\u{e9} \u{20ac}".into()),
    );
    g.root.push(
        "Latin",
        Value::ExoString(text::decode(&(0xA0..=0xFFu8).collect::<Vec<_>>())),
    );
    out.push(("cp1252_defined".into(), g));

    let mut g = gff("GFF ");
    g.root.push(
        "Undef",
        Value::ExoString(text::decode(&[0x81, 0x8D, 0x8F, 0x90, 0x9D, b'x'])),
    );
    out.push(("cp1252_undefined_bytes".into(), g));

    let mut g = gff("GFF ");
    g.root.push("Nul", Value::ExoString("before\0after".into()));
    out.push(("embedded_nul".into(), g));

    let mut g = gff("GFF ");
    g.root
        .push("Mixed", Value::ResRef(ResRef::new("MiXeD_Case")));
    out.push(("resref_mixed_case".into(), g));

    let mut g = gff("GFF ");
    g.root.push(
        "Long",
        Value::ResRef(ResRef::new("this_resref_is_longer_than_sixteen")),
    );
    out.push(("resref_over_16".into(), g));

    let mut g = gff("GFF ");
    g.root
        .push("Spaces", Value::ResRef(ResRef::new("  padded  ")));
    out.push(("resref_spaces".into(), g));

    let mut g = gff("GFF ");
    g.root.push(
        "Utf",
        Value::ResRef(ResRef::new(&text::decode(&[b'r', 0xE9, b's']))),
    );
    out.push(("resref_non_ascii".into(), g));

    let mut g = gff("GFF ");
    g.root.push("Dup", Value::Byte(1));
    g.root.push("Other", Value::Byte(2));
    g.root.push("Dup", Value::Byte(3));
    out.push(("duplicate_labels".into(), g));

    let mut g = gff("GFF ");
    g.root
        .push("Same", loc(None, &[(0, "first"), (0, "second")]));
    out.push(("locstring_duplicate_ids".into(), g));

    let mut g = gff("GFF ");
    g.root
        .push("Far", loc(None, &[(2 * 4000 + 1, "unknown language")]));
    out.push(("locstring_unknown_language".into(), g));

    let mut g = gff("GFF ");
    g.root.push("Ref", loc(Some(0x00FF_FFFF), &[]));
    g.root.push("Custom", loc(Some(0x0100_0001), &[]));
    out.push(("locstring_strrefs".into(), g));

    let mut g = gff("GFF ");
    g.root
        .push("SNaN", Value::Float(f32::from_bits(0x7F80_0001)));
    g.root
        .push("NaNPayload", Value::Float(f32::from_bits(0x7FC0_1234)));
    out.push(("float_nan_payloads".into(), g));

    let mut g = gff("GFF ");
    g.root.push("Ref", Value::StrRef(77));
    out.push(("strref_field".into(), g));

    let mut g = gff("GFF ");
    g.root.push(
        "Big",
        Value::Void((0..=255u8).cycle().take(100_000).collect()),
    );
    out.push(("big_void".into(), g));

    let mut g = gff("GFF ");
    for i in 0..300u32 {
        let mut s = Struct::new(i);
        s.push("Id", Value::Dword(i));
        g.root.fields.push(cotoroid_formats::gff::Field::new(
            format!("L{}", i % 50),
            Value::Struct(Box::new(s)),
        ));
    }
    out.push(("many_fields".into(), g));

    out.into_iter()
        .map(|(n, g)| (format!("{n}.gff"), g.to_bytes().expect("sample serialises")))
        .collect()
}

fn t(columns: &[&str], rows: &[&[Option<&str>]]) -> TwoDa {
    let mut tab = TwoDa::new(columns.iter().map(|c| (*c).to_string()).collect());
    for r in rows {
        tab.push_row(r.iter().map(|c| c.map(str::to_string)).collect());
    }
    tab
}

/// `(file name, bytes)` for the 2DA samples.
#[allow(clippy::vec_init_then_push)]
fn twoda_samples() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, TwoDa)> = Vec::new();
    out.push((
        "basic".into(),
        t(
            &["label", "value", "text"],
            &[
                &[Some("a"), Some("1"), Some("hello world")],
                &[Some("b"), None, Some("hello world")],
                &[None, Some("1"), None],
            ],
        ),
    ));
    out.push(("no_rows".into(), t(&["A", "B"], &[])));
    out.push(("one_cell".into(), t(&["only"], &[&[Some("x")]])));
    out.push((
        "all_empty".into(),
        t(&["A", "B"], &[&[None, None], &[None, None]]),
    ));
    out.push((
        "duplicate_columns".into(),
        t(&["A", "A"], &[&[Some("1"), Some("2")]]),
    ));
    out.push((
        "cp1252".into(),
        t(
            &["T"],
            &[&[Some("caf\u{e9} \u{2019}q\u{2019}")], &[Some("\u{20ac}")]],
        ),
    ));
    out.push((
        "undefined_cp1252".into(),
        t(&["T"], &[&[Some("\u{81}x\u{8d}")]]),
    ));
    let mut custom = t(&["A"], &[&[Some("1")], &[Some("2")]]);
    custom.rows[0].label = "first".into();
    custom.rows[1].label = "7".into();
    out.push(("custom_labels".into(), custom));
    out.push(("tab_in_cell".into(), t(&["A"], &[&[Some("a\tb")]])));
    out.push((
        "space_in_name".into(),
        t(&["Two Words", "x"], &[&[Some("1"), Some("2")]]),
    ));
    let wide = TwoDa {
        columns: (0..60).map(|i| format!("col{i}")).collect(),
        rows: (0..200)
            .map(|r| TwoDaRow {
                label: r.to_string(),
                cells: (0..60)
                    .map(|c| {
                        if (r + c) % 7 == 0 {
                            None
                        } else {
                            Some(format!("{}", (r * c) % 13))
                        }
                    })
                    .collect(),
            })
            .collect(),
    };
    out.push(("wide".into(), wide));

    let mut files: Vec<(String, Vec<u8>)> = out
        .into_iter()
        .map(|(n, tab)| {
            (
                format!("{n}.2da"),
                tab.to_binary().expect("sample serialises"),
            )
        })
        .collect();
    files.push((
        "text_v2_0.2da".into(),
        b"2DA V2.0\n\n   ID   Name\n 0 1  abc\n 1 **** \"two words\"\n 2 3 ****\n".to_vec(),
    ));
    files
}

/// Synthetic KEY, BIF, ERF and RIM files: empty, typical, duplicates,
/// uppercase and 16-byte names, descriptions.
fn archive_samples() -> Vec<(Vec<&'static str>, String, Vec<u8>)> {
    // (fuzz target dirs, file name, bytes)
    let rr = |s: &str| ResRef16::new(s).expect("valid resref");
    let mut out: Vec<(Vec<&'static str>, String, Vec<u8>)> = Vec::new();

    let mut erf = Erf::new(ErfKind::Erf);
    out.push((
        vec!["erf"],
        "empty.erf".into(),
        erf.to_bytes().expect("serialises"),
    ));
    erf = Erf::new(ErfKind::Mod);
    erf.header.build_year = 124;
    erf.header.build_day = 33;
    erf.header.descriptions = vec![
        LocalizedString {
            id: 0,
            text: "synthetic module".into(),
        },
        LocalizedString {
            id: 2,
            text: "synth\u{e9}tique".into(),
        },
    ];
    erf.push(rr("Alpha"), 2017, b"first".to_vec());
    erf.push(rr("alpha"), 2017, b"second".to_vec());
    erf.push(rr("ABCDEFGHIJKLMNOP"), 2027, vec![0xAB; 33]);
    erf.push(rr("empty"), 3, Vec::new());
    out.push((
        vec!["erf"],
        "module.mod".into(),
        erf.to_bytes().expect("serialises"),
    ));
    erf.header.kind = ErfKind::Sav;
    out.push((
        vec!["erf"],
        "save.sav".into(),
        erf.to_bytes().expect("serialises"),
    ));

    let mut rim = Rim::default();
    out.push((
        vec!["rim"],
        "empty.rim".into(),
        rim.to_bytes().expect("serialises"),
    ));
    rim.push(rr("Room01"), 3000, b"layout".to_vec());
    rim.push(rr("room01"), 3000, b"dup".to_vec());
    rim.push(rr("ABCDEFGHIJKLMNOP"), 2012, vec![1; 40]);
    rim.push(rr("nothing"), 3001, Vec::new());
    out.push((
        vec!["rim"],
        "typical.rim".into(),
        rim.to_bytes().expect("serialises"),
    ));

    let mut bif = Bif::default();
    out.push((
        vec!["bif"],
        "empty.bif".into(),
        bif.to_bytes().expect("serialises"),
    ));
    bif.resources = vec![
        BifResource {
            res_type: 2017,
            data: b"2DA V2.b\n".to_vec(),
        },
        BifResource {
            res_type: 3,
            data: Vec::new(),
        },
        BifResource {
            res_type: 2027,
            data: vec![0x5A; 64],
        },
    ];
    out.push((
        vec!["bif"],
        "typical.bif".into(),
        bif.to_bytes().expect("serialises"),
    ));

    let mut key = KeyFile::default();
    out.push((
        vec!["key"],
        "empty.key".into(),
        key.to_bytes().expect("serialises"),
    ));
    key.build_year = 103;
    key.build_day = 250;
    key.bifs = vec![
        KeyBifEntry {
            file_size: 1000,
            name: r"data\a.bif".into(),
            drives: 1,
        },
        KeyBifEntry {
            file_size: 2000,
            name: r"data\b.bif".into(),
            drives: 0,
        },
    ];
    for (name, ty, id) in [
        ("n_darthbandon", 2027u16, KeyEntry::make_id(0, 0)),
        ("dup", 2017, KeyEntry::make_id(0, 1)),
        ("dup", 2017, KeyEntry::make_id(1, 2)),
        ("abcdefghijklmnop", 3, KeyEntry::make_id(1, 3)),
        ("dangling", 2017, KeyEntry::make_id(7, 0)),
    ] {
        key.resources.push(KeyEntry {
            resref: rr(name),
            res_type: ty,
            resource_id: id,
        });
    }
    out.push((
        vec!["key"],
        "typical.key".into(),
        key.to_bytes().expect("serialises"),
    ));
    out
}

/// Deterministic xorshift for choosing mutation sites.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn mutations(name: &str, bytes: &[u8], rng: &mut Rng) -> Vec<(String, Vec<u8>)> {
    let mut out = vec![(name.to_string(), bytes.to_vec())];
    if bytes.is_empty() {
        return out;
    }
    for k in 0..24 {
        let mut b = bytes.to_vec();
        let flips = 1 + (rng.next() % 3) as usize;
        for _ in 0..flips {
            let at = (rng.next() % b.len() as u64) as usize;
            b[at] = (rng.next() & 0xFF) as u8;
        }
        out.push((format!("{name}.mut{k}"), b));
    }
    for k in 0..4 {
        let cut = (rng.next() % bytes.len() as u64) as usize;
        out.push((format!("{name}.cut{k}"), bytes[..cut].to_vec()));
    }
    out
}

fn write_all(dir: &Path, files: &[(String, Vec<u8>)]) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes)?;
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let dir = PathBuf::from(args.next().unwrap_or_default());
    if dir.as_os_str().is_empty() {
        eprintln!("usage: gen_samples (samples|seeds) <dir>");
        std::process::exit(2);
    }
    match mode.as_str() {
        "samples" => {
            write_all(&dir, &gff_samples())?;
            write_all(&dir, &twoda_samples())?;
            let archives: Vec<_> = archive_samples()
                .into_iter()
                .map(|(_, name, bytes)| (name, bytes))
                .collect();
            write_all(&dir, &archives)?;
        }
        "seeds" => {
            let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
            let mut gff_seeds = Vec::new();
            for (n, b) in gff_samples() {
                gff_seeds.extend(mutations(&n, &b, &mut rng));
            }
            let mut twoda_seeds = Vec::new();
            for (n, b) in twoda_samples() {
                twoda_seeds.extend(mutations(&n, &b, &mut rng));
            }
            write_all(&dir.join("gff"), &gff_seeds)?;
            write_all(&dir.join("twoda"), &twoda_seeds)?;
            for target in ["key", "bif", "erf", "rim"] {
                let mut seeds = Vec::new();
                for (targets, n, b) in archive_samples() {
                    if targets.contains(&target) {
                        seeds.extend(mutations(&n, &b, &mut rng));
                    }
                }
                write_all(&dir.join(target), &seeds)?;
            }
        }
        _ => {
            eprintln!("usage: gen_samples (samples|seeds) <dir>");
            std::process::exit(2);
        }
    }
    Ok(())
}
