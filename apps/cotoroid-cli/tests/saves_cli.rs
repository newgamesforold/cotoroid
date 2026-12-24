// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: the real `cotoroid-cli saves ...` binary against
//! synthetic labs. No game content is involved; the saves are built in code.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cotoroid_cli::saves_index::{SaveIndex, read_index};
use cotoroid_save::synthetic::SyntheticSave;

fn cli(lab: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        // Hermetic: config files are found from the cwd, so run from the temp lab
        // (never from the checkout, whose git-ignored local.paths.toml would win).
        .current_dir(lab)
        .env_remove("KOTOR_LAB_ROOT")
        .env_remove("KOTOR_GAME_ROOT")
        .env_remove("KOTOR_K1CP_ROOT")
        .env_remove("COTOROID_K2")
        .arg("--lab-root")
        .arg(lab)
        .arg("saves")
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn err(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

fn touch(p: &Path) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b"x").unwrap();
}

/// A lab with two install roots that differ only in their module lists.
fn lab() -> tempfile::TempDir {
    let lab = tempfile::Builder::new()
        .prefix("Lab Ünï ")
        .tempdir()
        .unwrap();
    let p = lab.path();
    for root in ["vanilla-reference", "k1cp-reference"] {
        touch(&p.join(format!("private/installs/{root}/chitin.key")));
        touch(&p.join(format!("private/installs/{root}/modules/mod_both.mod")));
    }
    touch(&p.join("private/installs/k1cp-reference/modules/mod_k1cp_only.rim"));
    touch(&p.join("private/installs/vanilla-reference/modules/mod_vanilla_only.mod"));
    lab
}

fn save(lab: &Path, parent: &str, module: &str, folder: &str, gold: u32) -> PathBuf {
    let mut s = SyntheticSave::new(module);
    s.folder_name = folder.to_owned();
    s.party.gold = gold;
    s.write_to(&lab.join("private/saves").join(parent)).unwrap()
}

fn index(lab: &Path) -> SaveIndex {
    read_index(&lab.join("private/saves/index/saves.json")).unwrap()
}

#[test]
fn index_scan_classify_dedupe_and_query() {
    let lab = lab();
    let p = lab.path();
    save(p, "pack one/inner", "mod_both", "000002 - Game1", 1);
    save(p, "pack one/inner", "mod_k1cp_only", "000003 - Game2", 2);
    save(p, "pack two", "mod_vanilla_only", "000004 - Game3", 3);
    save(p, "pack two", "mod_nowhere", "000005 - Game4", 4);
    // An exact copy elsewhere: deduplicated by content.
    save(p, "copy", "mod_both", "000002 - Game1", 1);
    // An incomplete folder: invalid, with a quarantine record.
    touch(&p.join("private/saves/pack two/000006 - Game5/savenfo.res"));

    let o = cli(p, &["index"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    assert!(
        text.contains("folders: 6 found") || text.contains("folders: 6"),
        "{text}"
    );
    assert!(text.contains("5 unique by content"), "{text}");
    assert!(text.contains("1 duplicates"), "{text}");

    let idx = index(p);
    assert_eq!(idx.count, 5);
    let by = |module: &str| {
        idx.saves
            .iter()
            .find(|e| e.module.as_deref() == Some(module))
            .unwrap()
    };
    assert_eq!(by("mod_both").classification.class, "either");
    assert_eq!(by("mod_k1cp_only").classification.class, "k1cp-consistent");
    assert_eq!(
        by("mod_vanilla_only").classification.class,
        "vanilla-consistent"
    );
    assert_eq!(
        by("mod_nowhere").classification.class,
        "references-unknown-content"
    );
    assert!(by("mod_both").classification.inferred);
    assert_eq!(by("mod_both").also_at.len(), 1);
    assert_eq!(by("mod_both").player.as_ref().unwrap().level, 2);
    assert_eq!(by("mod_both").globals.as_ref().unwrap().total, 5);
    let invalid = idx
        .saves
        .iter()
        .find(|e| e.classification.class == "invalid")
        .unwrap();
    assert_eq!(invalid.completeness, "partial");
    assert!(
        invalid
            .classification
            .reason
            .as_ref()
            .unwrap()
            .starts_with("incomplete")
    );

    // The quarantine record exists and nothing was copied or moved.
    let rec = p
        .join("private/saves/quarantine")
        .join(&invalid.id)
        .join("reason.txt");
    let reason = fs::read_to_string(rec).unwrap();
    assert!(reason.contains("class: invalid"));
    assert!(reason.contains("record only"));
    assert!(
        p.join("private/saves/pack two/000006 - Game5/savenfo.res")
            .is_file()
    );

    // Entries are sorted by path and the file is deterministic.
    let paths: Vec<&str> = idx.saves.iter().map(|e| e.path.as_str()).collect();
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    assert_eq!(paths, sorted);
    let first = fs::read(p.join("private/saves/index/saves.json")).unwrap();
    let o = cli(p, &["index"]);
    assert!(o.status.success());
    assert_eq!(
        fs::read(p.join("private/saves/index/saves.json")).unwrap(),
        first
    );

    // Query.
    let o = cli(
        p,
        &["query", "class=k1cp-consistent", "module=mod_k1cp_only"],
    );
    assert!(o.status.success(), "{}", err(&o));
    let lines: Vec<String> = out(&o).lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("000003 - Game2"));
    let o = cli(p, &["query", "class!=invalid kind=game level=2"]);
    assert_eq!(out(&o).lines().count(), 4, "{}", out(&o));
    let o = cli(p, &["query", "gold=3", "--json"]);
    assert!(out(&o).contains("mod_vanilla_only"));
    assert!(!cli(p, &["query", "colour=red"]).status.success());
}

#[test]
fn scan_with_roundtrip_reports_counts_and_writes_only_quarantine_records() {
    let lab = lab();
    let p = lab.path();
    let a = save(p, "a", "mod_both", "000002 - Game1", 1);
    let before = fs::read(a.join("SAVEGAME.sav")).unwrap();
    // A save whose SAVEGAME.sav is not an archive.
    let b = save(p, "a", "mod_both", "000003 - Game2", 2);
    fs::write(b.join("SAVEGAME.sav"), vec![b'x'; 400]).unwrap();

    let o = cli(p, &["scan", "--roundtrip"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    assert!(text.contains("savegame: 1 / 0 / 1"), "{text}");
    assert!(
        text.contains("SAVEGAME.sav byte-identical: 1 / 1"),
        "{text}"
    );
    assert!(text.contains("savegame: erf-bad-signature"), "{text}");
    assert!(text.contains("invalid: 1"), "{text}");
    // scan does not write the index; it did write a record.
    assert!(!p.join("private/saves/index").exists());
    assert_eq!(
        fs::read_dir(p.join("private/saves/quarantine"))
            .unwrap()
            .count(),
        1
    );
    // The save itself is untouched.
    assert_eq!(fs::read(a.join("SAVEGAME.sav")).unwrap(), before);

    // --no-quarantine writes nothing.
    fs::remove_dir_all(p.join("private/saves/quarantine")).unwrap();
    let o = cli(p, &["scan", "--no-quarantine"]);
    assert!(o.status.success());
    assert!(
        !p.join("private/saves/quarantine").exists(),
        "{:?}",
        fs::read_dir(p.join("private/saves"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect::<Vec<_>>()
    );
}

#[test]
fn scan_without_installs_is_unclassified_not_a_failure() {
    let lab = tempfile::tempdir().unwrap();
    let p = lab.path();
    save(p, "a", "any_module", "000002 - Game1", 1);
    let o = cli(p, &["scan", "--no-quarantine"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    assert!(text.contains("unclassified: 1"), "{text}");
    assert!(text.contains("catalogue is blind"), "{text}");
}

#[test]
fn explicit_dirs_replace_the_defaults_and_missing_ones_are_noted() {
    let lab = lab();
    let p = lab.path();
    let a = save(p, "a", "mod_both", "000002 - Game1", 1);
    let o = cli(
        p,
        &[
            "scan",
            "--no-quarantine",
            a.parent().unwrap().to_str().unwrap(),
        ],
    );
    assert!(out(&o).contains("folders: 1 found"), "{}", out(&o));
    let o = cli(
        p,
        &[
            "scan",
            "--no-quarantine",
            p.join("nowhere").to_str().unwrap(),
        ],
    );
    let text = out(&o);
    assert!(
        text.contains("0 folders") || text.contains("note:"),
        "{text}"
    );
}

#[test]
fn intake_extracts_only_below_community_and_refuses_hostile_zips() {
    use std::io::Write;
    let lab = lab();
    let p = lab.path();
    let opts = zip::write::SimpleFileOptions::default();

    let good = p.join("good.zip");
    {
        let mut w = zip::ZipWriter::new(fs::File::create(&good).unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let dir = SyntheticSave::new("mod_both").write_to(tmp.path()).unwrap();
        for e in fs::read_dir(&dir).unwrap().flatten() {
            w.start_file(
                format!("pack/000002 - Game1/{}", e.file_name().to_string_lossy()),
                opts,
            )
            .unwrap();
            w.write_all(&fs::read(e.path()).unwrap()).unwrap();
        }
        w.finish().unwrap();
    }
    let o = cli(
        p,
        &[
            "intake",
            good.to_str().unwrap(),
            "--source",
            "synthetic-src",
            "--pack-id",
            "p1",
            "--downloaded",
            "2026-10-21",
            "--uploader",
            "someone",
        ],
    );
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    let dest = p.join("private/saves/community/synthetic-src/p1");
    assert!(dest.join("provenance.toml").is_file());
    assert!(dest.join("pack/000002 - Game1/SAVEGAME.sav").is_file());
    assert!(out(&o).contains("1 unique by content"));

    // The new pack is found by a later index run.
    assert!(cli(p, &["index"]).status.success());
    assert_eq!(index(p).count, 1);

    // A hostile zip is refused with a non-zero exit and writes nothing else.
    let evil = p.join("evil.zip");
    {
        let mut w = zip::ZipWriter::new(fs::File::create(&evil).unwrap());
        w.start_file("../../../escape.res", opts).unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap();
    }
    let o = cli(
        p,
        &[
            "intake",
            evil.to_str().unwrap(),
            "--source",
            "synthetic-src",
            "--pack-id",
            "p2",
        ],
    );
    assert!(!o.status.success());
    assert!(err(&o).contains("refused"), "{}", err(&o));
    assert!(!p.join("private/saves/community/synthetic-src/p2").exists());
    assert!(!p.join("escape.res").exists());
    assert!(!p.parent().unwrap().join("escape.res").exists());

    // A source that is not a slug cannot leave community/.
    let o = cli(p, &["intake", good.to_str().unwrap(), "--source", "../x"]);
    assert!(!o.status.success());
}

#[test]
fn intake_dir_dry_run_then_real_run_and_argument_rules() {
    let lab = lab();
    let p = lab.path();
    // An extracted pack (synthetic) beside the saves root, plus a stand-in for
    // the archive it came from. The archive is hashed, never opened.
    let tree = p.join("private/saves/Extracted Pack");
    save(p, "Extracted Pack/inner", "mod_both", "000002 - Game1", 100);
    fs::write(tree.join("About.txt"), b"readme").unwrap();
    let archive = p.join("pack.7z");
    fs::write(&archive, b"7z-not-a-zip").unwrap();
    let before = fs::read(tree.join("About.txt")).unwrap();
    let d = tree.to_str().unwrap();
    let a = archive.to_str().unwrap();

    // Exactly one input; the archive options belong to --dir.
    assert!(!cli(p, &["intake", "--source", "s"]).status.success());
    assert!(
        !cli(p, &["intake", a, "--dir", d, "--source", "s"])
            .status
            .success()
    );
    assert!(
        !cli(p, &["intake", a, "--archive", a, "--source", "s"])
            .status
            .success()
    );
    assert!(
        !cli(
            p,
            &[
                "intake",
                "--dir",
                d,
                "--archive",
                a,
                "--archive-sha256",
                "00",
                "--source",
                "s"
            ]
        )
        .status
        .success()
    );

    // Dry run: reports, writes nothing.
    let args = |dry: bool| {
        let mut v = vec![
            "intake",
            "--dir",
            d,
            "--archive",
            a,
            "--source",
            "community-pack",
            "--pack-id",
            "p1",
            "--claimed-k1cp",
            "unknown",
            "--downloaded",
            "2026-10-22",
        ];
        if dry {
            v.push("--dry-run");
        }
        v
    };
    let o = cli(p, &args(true));
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    let text = out(&o);
    assert!(text.contains("dry run: nothing was written"), "{text}");
    assert!(text.contains("intake mode: extracted-dir"), "{text}");
    assert!(text.contains("would take in: 6 files"), "{text}");
    assert!(!p.join("private/saves/community").exists());
    assert!(!p.join("private/saves/quarantine").exists());

    // The real run copies and records the provenance.
    let o = cli(p, &args(false));
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    let dest = p.join("private/saves/community/community-pack/p1");
    let prov = fs::read_to_string(dest.join("provenance.toml")).unwrap();
    let t: toml::Table = toml::from_str(&prov).unwrap();
    assert_eq!(t["intake_mode"].as_str().unwrap(), "extracted-dir");
    assert_eq!(t["extracted_by"].as_str().unwrap(), "external");
    assert_eq!(t["archive_name"].as_str().unwrap(), "pack.7z");
    assert!(
        text.contains(t["tree_sha256"].as_str().unwrap()),
        "dry run and real run agree on the tree hash"
    );
    assert!(dest.join("About.txt").is_file());
    assert_eq!(fs::read(tree.join("About.txt")).unwrap(), before);

    // A second run does not overwrite.
    let o = cli(p, &args(false));
    assert!(!o.status.success());
    assert!(dest.join("provenance.toml").is_file());
}

/// KotOR II's party-table additions reach the index as counts
/// (`specs/saves.md` section 12.4); a KotOR I save's entry has no such field,
/// so the existing index is unchanged.
#[test]
fn a_kotor_ii_save_is_indexed_with_its_counts() {
    let lab = lab();
    let p = lab.path();
    save(p, "kotor1", "mod_both", "000002 - Game1", 1);
    let mut s = SyntheticSave::new_k2("mod_both");
    s.folder_name = "000003 - Game2".to_owned();
    s.party.gold = 7;
    s.party.influence = vec![-1, 50, 0, 100, -1, -1, -1, -1, -1, -1, -1, -1];
    s.party.available_puppets[1].available = true;
    s.party.puppets = vec![1];
    s.party.declared_puppets = Some(1);
    s.write_to(&p.join("private/saves/kotor2")).unwrap();

    let o = cli(p, &["index"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    assert!(text.contains("KotOR II saves: 1"), "{text}");

    let idx = index(p);
    assert_eq!(idx.count, 2);
    let k2 = idx
        .saves
        .iter()
        .find(|e| e.party.as_ref().unwrap().gold == 7);
    let k = k2
        .and_then(|e| e.party.as_ref())
        .and_then(|p| p.kotor2.as_ref())
        .expect("the KotOR II counts");
    assert_eq!(
        (
            k.available_companions,
            k.influence_set,
            k.components,
            k.chemicals,
            k.available_puppets,
            k.active_puppets,
            k.swoop_rows
        ),
        (2, 3, Some(120), Some(45), 1, 1, 3)
    );
    let k1 = idx
        .saves
        .iter()
        .find(|e| e.party.as_ref().unwrap().gold == 1)
        .unwrap();
    assert!(k1.party.as_ref().unwrap().kotor2.is_none());
    // A KotOR I entry's JSON carries no new key.
    let json = fs::read_to_string(p.join("private/saves/index/saves.json")).unwrap();
    assert_eq!(json.matches("\"kotor2\"").count(), 1, "{json}");
}
