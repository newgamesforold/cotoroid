// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Hostile and damaged inputs: truncation at every length, byte flips,
//! oversized claims, deep nesting, too many files, and proptest no-panic
//! properties for every parser and for whole folders. Everything is
//! synthetic.

use std::fs;
use std::path::Path;

use cotoroid_formats::erf::ErfKind;
use cotoroid_save::container::{
    ErfArchive, ErfEntry, ErfLimits, ErfTables, HEADER_SIZE, KEY_ENTRY_SIZE, TYPE_IFO, TYPE_SAV,
};
use cotoroid_save::limits::{MAX_ERF_DEPTH, MAX_FOLDER_ENTRIES};
use cotoroid_save::synthetic::SyntheticSave;
use cotoroid_save::{
    Completeness, ContainerError, FileKind, GlobalVars, ModuleSummary, OriginalSave, Part,
    PartyTable, PlayerTemplate, SaveError, SaveInfo,
};
use proptest::prelude::*;

fn write_folder(dir: &Path, s: &SyntheticSave) -> std::path::PathBuf {
    s.write_to(dir).unwrap()
}

/// Exercise every parser on `bytes`; the result is irrelevant, only that
/// nothing panics.
fn poke_all(bytes: &[u8]) {
    let _ = SaveInfo::parse(bytes);
    let _ = GlobalVars::parse(bytes);
    let _ = PartyTable::parse(bytes);
    let _ = PlayerTemplate::parse(bytes);
    let _ = ErfTables::from_slice(bytes, ErfLimits::for_depth(1));
    let _ = ErfTables::from_slice(bytes, ErfLimits::for_depth(2));
    if let Ok(a) = ErfArchive::from_bytes(bytes, 1) {
        for i in 0..a.entries.len() {
            let _ = a.open_nested(i);
        }
        let _ = a.to_bytes();
    }
    let _ = ModuleSummary::from_bytes(bytes, 2);
}

#[test]
fn truncating_any_file_at_any_length_never_panics() {
    let s = SyntheticSave::new("syn_m01aa");
    let files = [
        s.info.to_gff().to_bytes().unwrap(),
        s.globals.to_gff().to_bytes().unwrap(),
        s.party.to_gff().to_bytes().unwrap(),
        s.savegame_archive().to_bytes().unwrap(),
    ];
    for bytes in &files {
        for len in 0..bytes.len() {
            poke_all(&bytes[..len]);
        }
        // Every strict prefix of a valid file is an error for its own parser.
    }
    let sav = &files[3];
    for len in 0..sav.len() {
        assert!(
            ErfTables::from_slice(&sav[..len], ErfLimits::for_depth(1)).is_err(),
            "prefix {len} of {} parsed",
            sav.len()
        );
    }
}

#[test]
fn flipping_each_byte_never_panics() {
    let s = SyntheticSave::new("syn_m01aa");
    let sav = s.savegame_archive().to_bytes().unwrap();
    // Headers and tables are the interesting part; sample the data too.
    let interesting = HEADER_SIZE + 3 * (KEY_ENTRY_SIZE + 8) + 40;
    for i in (0..sav.len().min(interesting)).chain((interesting..sav.len()).step_by(7)) {
        for flip in [0x01u8, 0x80, 0xFF] {
            let mut b = sav.clone();
            b[i] ^= flip;
            poke_all(&b);
        }
    }
    let gff = s.globals.to_gff().to_bytes().unwrap();
    for i in 0..gff.len() {
        let mut b = gff.clone();
        b[i] ^= 0xFF;
        poke_all(&b);
    }
}

#[test]
fn oversized_claims_in_a_folder_are_errors_not_allocations() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyntheticSave::new("syn_m01aa");
    let path = write_folder(dir.path(), &s);
    let sav_path = path.join("SAVEGAME.sav");
    let mut b = fs::read(&sav_path).unwrap();
    // Entry count and a resource size claim 4 GiB.
    b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&sav_path, &b).unwrap();
    let save = OriginalSave::open(&path).unwrap();
    assert!(matches!(
        save.savegame,
        Part::Failed(SaveError::Container {
            source: ContainerError::TooManyEntries { .. },
            ..
        })
    ));
    assert_eq!(save.completeness, Completeness::Complete);
    assert!(!save.is_fully_loaded());
    // The other files still loaded.
    assert!(save.info.loaded().is_some() && save.globals.loaded().is_some());
}

#[test]
fn malformed_nested_archives_fail_only_their_module() {
    let mut s = SyntheticSave::new("syn_m01aa");
    s.modules.push(cotoroid_save::synthetic::SyntheticModule {
        name: "syn_m02aa".into(),
        classes: vec![(1, 4)],
        with_ifo: true,
    });
    let mut archive = s.savegame_archive();
    // Corrupt the second module's nested ERF header.
    let idx = archive.find("syn_m02aa", TYPE_SAV).unwrap();
    archive.entries[idx].data[0] = b'Q';
    let dir = tempfile::tempdir().unwrap();
    let path = write_folder(dir.path(), &s);
    fs::write(path.join("SAVEGAME.sav"), archive.to_bytes().unwrap()).unwrap();
    let save = OriginalSave::open(&path).unwrap();
    let sg = save.savegame.loaded().expect("outer archive is fine");
    assert!(sg.module_summary_by_name("syn_m01aa").unwrap().is_some());
    assert!(matches!(
        sg.module_summary_by_name("syn_m02aa"),
        Err(SaveError::Container {
            source: ContainerError::BadSignature { .. },
            ..
        })
    ));
    assert_eq!(sg.module_summary_by_name("absent").unwrap(), None);
    assert!(sg.module_summary(0).is_ok());
    assert!(sg.module_summary(99).is_err());
}

#[test]
fn deeply_nested_archives_stop_at_the_depth_limit() {
    let mut bytes = ErfArchive::new(ErfKind::Mod, 1, 1).to_bytes().unwrap();
    for _ in 0..(MAX_ERF_DEPTH + 5) {
        let mut a = ErfArchive::new(ErfKind::Mod, 1, 1);
        a.entries
            .push(ErfEntry::new("inner", TYPE_SAV, bytes).unwrap());
        bytes = a.to_bytes().unwrap();
    }
    let mut level = ErfArchive::from_bytes(&bytes, 1).unwrap();
    for expected_depth in 2..=MAX_ERF_DEPTH {
        level = level.open_nested(0).unwrap();
        assert_eq!(level.depth, expected_depth);
    }
    assert_eq!(
        level.open_nested(0),
        Err(ContainerError::NestingTooDeep { max: MAX_ERF_DEPTH })
    );
    // A module summary of an archive that nests further never recurses.
    let m = ModuleSummary::from_bytes(&bytes, 2).unwrap();
    assert_eq!(m.entries, 1);
}

#[test]
fn a_folder_with_too_many_entries_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyntheticSave::new("syn_m01aa");
    let path = write_folder(dir.path(), &s);
    let existing = fs::read_dir(&path).unwrap().count();
    for i in 0..(MAX_FOLDER_ENTRIES - existing) {
        fs::write(path.join(format!("extra{i}.bin")), b"x").unwrap();
    }
    // Exactly at the limit: fine, and the extras are listed, never opened.
    let save = OriginalSave::open(&path).unwrap();
    assert_eq!(save.extra_files.len(), MAX_FOLDER_ENTRIES - existing);
    fs::write(path.join("one-too-many.bin"), b"x").unwrap();
    assert_eq!(
        OriginalSave::open(&path).unwrap_err(),
        SaveError::TooManyEntries {
            max: MAX_FOLDER_ENTRIES
        }
    );
}

#[test]
fn directories_and_odd_names_are_recorded_not_entered() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyntheticSave::new("syn_m01aa");
    let path = write_folder(dir.path(), &s);
    fs::create_dir(path.join("sub")).unwrap();
    fs::write(path.join("sub").join("savenfo.res"), b"ignored").unwrap();
    fs::write(path.join("notes.txt"), b"hello").unwrap();
    // A directory named like a save file is not a regular file.
    fs::remove_file(path.join("Screen.tga")).unwrap();
    fs::create_dir(path.join("Screen.tga")).unwrap();
    let save = OriginalSave::open(&path).unwrap();
    assert_eq!(save.other_entries.len(), 2);
    assert_eq!(save.extra_files.len(), 1);
    assert!(matches!(
        save.screen,
        Part::Failed(SaveError::NotRegularFile { .. })
    ));
    assert!(save.info.loaded().is_some());
}

#[test]
fn symlinked_save_files_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyntheticSave::new("syn_m01aa");
    let path = write_folder(dir.path(), &s);
    let outside = dir.path().join("outside.res");
    fs::copy(path.join("savenfo.res"), &outside).unwrap();
    fs::remove_file(path.join("savenfo.res")).unwrap();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, path.join("savenfo.res")).is_ok();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, path.join("savenfo.res")).is_ok();
    #[cfg(not(any(unix, windows)))]
    let linked = false;
    if !linked {
        // Creating symlinks needs a privilege on Windows; nothing to test.
        eprintln!("symlinks cannot be created here; skipped");
        return;
    }
    let save = OriginalSave::open(&path).unwrap();
    assert!(matches!(
        save.info,
        Part::Failed(SaveError::NotRegularFile {
            file: FileKind::SaveNfo
        })
    ));
}

#[test]
fn partial_folders_open_with_what_they_have() {
    // The owner's incomplete folder: savenfo.res and Screen.tga only.
    let dir = tempfile::tempdir().unwrap();
    let s = SyntheticSave::new("syn_m01aa");
    let path = write_folder(dir.path(), &s);
    for f in ["GLOBALVARS.res", "PARTYTABLE.res", "SAVEGAME.sav"] {
        fs::remove_file(path.join(f)).unwrap();
    }
    let save = OriginalSave::open(&path).unwrap();
    assert_eq!(
        save.completeness,
        Completeness::Partial {
            missing: vec![
                FileKind::GlobalVars,
                FileKind::PartyTable,
                FileKind::SaveGame
            ]
        }
    );
    assert!(save.info.loaded().is_some());
    assert!(save.screen.loaded().is_some());
    assert!(save.failures().is_empty());
    assert!(!save.is_fully_loaded());
    let reason = cotoroid_save::classify::invalid_reason(&save).unwrap();
    assert!(reason.starts_with("incomplete: missing "), "{reason}");
}

#[test]
fn file_names_are_matched_case_insensitively() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyntheticSave::new("syn_m01aa");
    let path = write_folder(dir.path(), &s);
    fs::rename(path.join("savenfo.res"), path.join("tmp")).unwrap();
    fs::rename(path.join("tmp"), path.join("SAVENFO.RES")).unwrap();
    fs::rename(path.join("Screen.tga"), path.join("tmp")).unwrap();
    fs::rename(path.join("tmp"), path.join("screen.tga")).unwrap();
    let save = OriginalSave::open(&path).unwrap();
    assert!(save.is_fully_loaded());
    assert!(save.file_size(FileKind::SaveNfo).is_some());
}

#[test]
fn the_entry_name_spelling_is_irrelevant_for_lookup() {
    let s = SyntheticSave::new("SYN_M01AA");
    let dir = tempfile::tempdir().unwrap();
    let path = write_folder(dir.path(), &s);
    let save = OriginalSave::open(&path).unwrap();
    let sg = save.savegame.loaded().unwrap();
    // Stored as `SYN_M01AA`, found as lowercase.
    assert!(sg.find("syn_m01aa", TYPE_SAV).is_some());
    assert_eq!(save.info.loaded().unwrap().last_module, "syn_m01aa");
    let _ = TYPE_IFO;
}

fn mutated(base: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
    let len = base.len();
    (
        proptest::collection::vec((0..len.max(1), any::<u8>()), 0..8),
        0..=len,
    )
        .prop_map(move |(edits, cut)| {
            let mut b = base.clone();
            for (i, v) in edits {
                if let Some(x) = b.get_mut(i) {
                    *x = v;
                }
            }
            b.truncate(cut);
            b
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn arbitrary_bytes_never_panic_any_parser(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        poke_all(&bytes);
    }

    #[test]
    fn mutated_saves_never_panic(
        sav in mutated(SyntheticSave::new("syn_m01aa").savegame_archive().to_bytes().unwrap()),
        gv in mutated(SyntheticSave::new("syn_m01aa").globals.to_gff().to_bytes().unwrap()),
        pt in mutated(SyntheticSave::new("syn_m01aa").party.to_gff().to_bytes().unwrap()),
    ) {
        poke_all(&sav);
        poke_all(&gv);
        poke_all(&pt);
    }

    #[test]
    fn a_valid_archive_survives_the_round_trip(
        names in proptest::collection::vec("[A-Za-z0-9_]{1,16}", 0..12),
        sizes in proptest::collection::vec(0usize..64, 0..12),
        year in any::<u32>(),
        day in any::<u32>(),
    ) {
        let mut a = ErfArchive::new(ErfKind::Mod, year, day);
        for (n, s) in names.iter().zip(sizes.iter().cycle()) {
            a.entries.push(ErfEntry::new(n, (*s % 7) as u16, vec![*s as u8; *s]).unwrap());
        }
        let bytes = a.to_bytes().unwrap();
        let back = ErfArchive::from_bytes(&bytes, 1).unwrap();
        prop_assert_eq!(&back, &a);
        prop_assert_eq!(back.to_bytes().unwrap(), bytes);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn whole_folders_of_arbitrary_files_never_panic(
        nfo in proptest::collection::vec(any::<u8>(), 0..300),
        gv in proptest::collection::vec(any::<u8>(), 0..300),
        pt in proptest::collection::vec(any::<u8>(), 0..300),
        sav in proptest::collection::vec(any::<u8>(), 0..400),
        mutate_real in any::<bool>(),
        cut in 0usize..4000,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("000002 - Game1");
        fs::create_dir(&folder).unwrap();
        if mutate_real {
            let real = SyntheticSave::new("syn_m01aa");
            let sav_bytes = real.savegame_archive().to_bytes().unwrap();
            let cut = cut.min(sav_bytes.len());
            fs::write(folder.join("SAVEGAME.sav"), &sav_bytes[..cut]).unwrap();
            fs::write(folder.join("savenfo.res"), real.info.to_gff().to_bytes().unwrap()).unwrap();
        } else {
            fs::write(folder.join("SAVEGAME.sav"), &sav).unwrap();
            fs::write(folder.join("savenfo.res"), &nfo).unwrap();
        }
        fs::write(folder.join("GLOBALVARS.res"), &gv).unwrap();
        fs::write(folder.join("PARTYTABLE.res"), &pt).unwrap();
        let save = OriginalSave::open(&folder).unwrap();
        let _ = cotoroid_save::classify::invalid_reason(&save);
        let _ = cotoroid_save::SaveEvidence::gather(&save);
        let _ = cotoroid_save::digest::digest_folder(&save).unwrap();
        if let Part::Loaded(sg) = &save.savegame {
            let _ = sg.summary();
            let _ = sg.read_archive();
            for (i, _) in sg.module_entries() {
                let _ = sg.module_summary(i);
            }
        }
    }
}

// ---- KotOR II additions ---------------------------------------

mod k2 {
    use super::*;
    use cotoroid_formats::gff::{Gff, Struct, Value};
    use cotoroid_save::SaveImage;
    use cotoroid_save::limits::MAX_PT_LIST_ENTRIES;

    fn set(gff: &mut Gff, label: &str, value: Value) {
        match gff.root.fields.iter_mut().find(|f| f.label == label) {
            Some(f) => f.value = value,
            None => gff.root.push(label, value),
        }
    }

    #[test]
    fn a_kotor_ii_synthetic_save_opens_completely_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = SyntheticSave::new_k2("syn_m01aa");
        s.avail_pups = vec![0, 2];
        let path = write_folder(dir.path(), &s);
        let save = OriginalSave::open(&path).unwrap();
        assert_eq!(save.completeness, Completeness::Complete);
        assert!(save.is_fully_loaded(), "{:?}", save.failures());
        let party = save.party.loaded().unwrap();
        assert!(party.is_kotor2());
        assert_eq!(
            (party.available_npcs.len(), party.influence.len()),
            (12, 12)
        );
        assert_eq!(party.swoop, [Some(0), Some(3), Some(9)]);
        assert!(save.warnings().is_empty(), "{:?}", save.warnings());
        let summary = save.savegame.loaded().unwrap().summary();
        assert_eq!(summary.avail_pup_slots, vec![0, 2]);
        // The puppet entries are not counted among "other" entries.
        assert_eq!(summary.other, 0);
    }

    #[test]
    fn truncating_and_flipping_the_kotor_ii_files_never_panics() {
        let s = SyntheticSave::new_k2("syn_m01aa");
        for bytes in [
            s.info.to_gff().to_bytes().unwrap(),
            s.party.to_gff().to_bytes().unwrap(),
        ] {
            for len in 0..bytes.len() {
                poke_all(&bytes[..len]);
            }
            for i in 0..bytes.len() {
                for flip in [0x01u8, 0x80, 0xFF] {
                    let mut b = bytes.clone();
                    b[i] ^= flip;
                    poke_all(&b);
                }
            }
        }
    }

    #[test]
    fn oversized_and_ill_typed_kotor_ii_fields_never_panic() {
        let s = SyntheticSave::new_k2("syn_m01aa");
        let hostile = [
            Value::Int(-1),
            Value::Dword(u32::MAX),
            Value::Float(f32::NAN),
            Value::ExoString("x".repeat(70_000)),
            Value::List(Vec::new()),
            Value::List(vec![Struct::new(0); MAX_PT_LIST_ENTRIES + 1]),
            Value::Struct(Box::new(Struct::new(0))),
            Value::Void(vec![0; 64]),
        ];
        for label in cotoroid_save::labels::LABELS.iter().map(|(_, l)| *l) {
            for v in &hostile {
                let mut p = s.party.to_gff();
                set(&mut p, label, v.clone());
                if let Ok(bytes) = p.to_bytes() {
                    // A list over the bound is an error, anything else loads.
                    let r = PartyTable::parse(&bytes);
                    // The two KotOR I labels in the table keep their strict
                    // reading (a wrong type is an error there).
                    let strict = ["PT_CONTROLLED_NP", "PT_COST_MULT_LIS"].contains(&label);
                    if let Err(e) = &r {
                        assert!(
                            matches!(e, SaveError::TooMany { .. })
                                || (strict && matches!(e, SaveError::WrongFieldType { .. })),
                            "{label}: unexpected {e}"
                        );
                    }
                }
                let mut n = s.info.to_gff();
                set(&mut n, label, v.clone());
                if let Ok(bytes) = n.to_bytes() {
                    let _ = SaveInfo::parse(&bytes);
                }
            }
        }
    }

    #[test]
    fn puppet_creatures_that_do_not_read_or_are_out_of_range_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = SyntheticSave::new_k2("syn_m01aa");
        s.avail_pups = vec![0, 1, 2];
        let path = write_folder(dir.path(), &s);
        // Replace puppet 1's entry by bytes that are not a GFF, and add an
        // entry with a slot number no table has.
        let mut archive = s.savegame_archive();
        for e in &mut archive.entries {
            if e.name() == "availpup1" {
                e.data = vec![0xAB; 40];
            }
        }
        archive.entries.extend(ErfEntry::new(
            "AVAILPUP200",
            cotoroid_save::container::TYPE_UTC,
            Gff::new(cotoroid_formats::gff::FileType(*b"UTC "))
                .to_bytes()
                .unwrap(),
        ));
        fs::write(path.join("SAVEGAME.sav"), archive.to_bytes().unwrap()).unwrap();
        let image = SaveImage::read(&OriginalSave::open(&path).unwrap());
        // The module archive of the plain synthetic save has dummy parts, so
        // the image itself may be refused; the container is what is checked.
        let save = OriginalSave::open(&path).unwrap();
        let summary = save.savegame.loaded().unwrap().summary();
        assert_eq!(summary.avail_pup_slots, vec![0, 1, 2, 200]);
        drop(image);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn mutated_kotor_ii_files_never_panic(
            pt in mutated(SyntheticSave::new_k2("syn_m01aa").party.to_gff().to_bytes().unwrap()),
            nfo in mutated(SyntheticSave::new_k2("syn_m01aa").info.to_gff().to_bytes().unwrap()),
        ) {
            poke_all(&pt);
            poke_all(&nfo);
        }
    }
}
