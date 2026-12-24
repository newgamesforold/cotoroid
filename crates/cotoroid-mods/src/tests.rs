// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the [`ModManager`] (M1 behaviour and the mods folder choice).

use super::*;
use std::fs;
use std::io::Write;

struct Fx {
    _dir: tempfile::TempDir,
    mods: std::path::PathBuf,
    mgr: ModManager,
}

fn fx() -> Fx {
    let dir = tempfile::tempdir().expect("tempdir");
    let mods = dir.path().join("mods");
    fs::create_dir_all(&mods).expect("mods");
    let mgr = ModManager::new(
        Some(&mods),
        &dir.path().join("cache"),
        &dir.path().join("config/mods.toml"),
    );
    Fx {
        _dir: dir,
        mods,
        mgr,
    }
}

fn put(fx: &Fx, rel: &str, body: &str) {
    let p = fx.mods.join(rel);
    fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    fs::write(p, body).expect("write");
}

fn zip(fx: &Fx, name: &str, files: &[(&str, &str)]) {
    let file = fs::File::create(fx.mods.join(name)).expect("create");
    let mut z = zip::ZipWriter::new(file);
    for (n, b) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default())
            .expect("start");
        z.write_all(b.as_bytes()).expect("write");
    }
    z.finish().expect("finish");
}

fn names(s: &Status) -> Vec<&str> {
    s.mods.iter().map(|m| m.entry.name.as_str()).collect()
}

#[test]
fn status_does_not_write_the_list_and_edits_do() {
    let fx = fx();
    put(&fx, "001 plain/Override/a.tga", "a");
    put(&fx, "002 variants/A/dialog.tlk", "1");
    put(&fx, "002 variants/B/dialog.tlk", "2");
    zip(
        &fx,
        "003 patch.zip",
        &[("tslpatchdata/changes.ini", "[Settings]\n")],
    );
    put(&fx, "notes.txt", "n");

    let s = fx.mgr.status().expect("status");
    assert_eq!(names(&s), ["001 plain", "002 variants", "003 patch.zip"]);
    assert_eq!(s.ignored, ["notes.txt"]);
    assert!(!fx.mgr.list_path.exists());
    assert_eq!(s.changes.len(), 3);
    assert_eq!(s.mods[0].badges, [Badge::New]);
    assert!(s.mods[0].entry.enabled);
    assert_eq!(s.mods[1].badges, [Badge::New, Badge::NeedsChoice]);
    assert!(!s.mods[1].entry.enabled);
    assert_eq!(s.mods[2].kind_label(), "patcher");

    // Enabling a mod that needs a choice is refused.
    let err = fx.mgr.enable("002").unwrap_err();
    assert!(
        matches!(err, Error::Op(ops::OpError::NeedsChoice(_))),
        "{err}"
    );
    assert!(!fx.mgr.list_path.exists());

    let s = fx
        .mgr
        .set_options("002", &["B".to_owned()])
        .expect("option");
    assert!(fx.mgr.list_path.exists());
    assert!(s.changes.is_empty());
    assert_eq!(s.mods[1].entry.options, ["B"]);
    assert_eq!(s.mods[1].badges, []);
    let s = fx.mgr.enable("002").expect("enable");
    assert!(s.mods[1].entry.enabled);

    let s = fx
        .mgr
        .move_mod("003", Placement::Before("001"))
        .expect("move");
    assert_eq!(names(&s), ["003 patch.zip", "001 plain", "002 variants"]);
    let s = fx.mgr.disable("001 plain").expect("disable");
    assert!(!s.mods[1].entry.enabled);

    // The order survives a rescan; the file now exists, so nothing is "new".
    let again = fx.mgr.status().expect("status");
    assert_eq!(
        names(&again),
        ["003 patch.zip", "001 plain", "002 variants"]
    );
    assert!(again.changes.is_empty());
}

#[test]
fn refresh_follows_the_folder() {
    let fx = fx();
    put(&fx, "a/Override/x.tga", "x");
    put(&fx, "c/Override/y.tga", "y");
    fx.mgr.status().expect("status");
    fx.mgr.set_options("a", &[]).expect("save the list");

    put(&fx, "b/Override/z.tga", "z");
    fs::remove_dir_all(fx.mods.join("c")).expect("rm");
    put(&fx, "a/Override/x.tga", "changed");
    let s = fx.mgr.status().expect("status");
    assert_eq!(names(&s), ["a", "b", "c"]);
    let badges: Vec<_> = s.mods.iter().map(|m| m.badges.clone()).collect();
    assert_eq!(badges[0], [Badge::Updated]);
    assert_eq!(badges[1], [Badge::New]);
    assert_eq!(badges[2], [Badge::Missing]);
    assert!(s.mods[2].detection.is_none());
    assert!(fx.mgr.enable("c").is_err());
}

#[test]
fn a_broken_archive_is_refused_not_fatal() {
    let fx = fx();
    put(&fx, "bad.zip", "not a zip");
    put(&fx, "ok/Override/a.tga", "a");
    let s = fx.mgr.status().expect("status");
    let bad = &s.mods[0];
    assert!(matches!(bad.badges.last(), Some(Badge::Refused(_))));
    assert!(!bad.entry.enabled);
    assert!(s.mods[1].entry.enabled);
}

#[test]
fn without_the_archive_tool_only_7z_and_rar_mods_wait_for_it() {
    let mut fx = fx();
    put(&fx, "a.7z", "not opened");
    put(&fx, "b.rar", "not opened");
    put(&fx, "broken.zip", "not a zip");
    zip(&fx, "c.zip", &[("Override/c.tga", "c")]);
    put(&fx, "d/Override/d.tga", "d");
    fx.mgr.unpacker = Some(Err("none here".to_owned()));
    let s = fx.mgr.status().expect("status");
    // Another refusal is not blamed on the tool.
    assert_eq!(s.needs_unpacker, ["a.7z", "b.rar"]);
    let refused = |s: &Status, name: &str| {
        s.mods
            .iter()
            .find(|m| m.entry.name == name)
            .expect("listed")
            .badges
            .iter()
            .any(|b| matches!(b, Badge::Refused(_)))
    };
    assert!(refused(&s, "a.7z") && refused(&s, "b.rar") && refused(&s, "broken.zip"));
    assert!(!refused(&s, "c.zip") && !refused(&s, "d"));

    // Once it is installed, the next rescan opens them: the refusal is not remembered.
    let Ok(tool) = archive::find_tar() else {
        eprintln!("SKIPPED the second half: bsdtar not installed");
        return;
    };
    fx.mgr.unpacker = Some(Ok(tool));
    // libarchive reads an archive by its content, so a zip under a .7z name will do.
    zip(&fx, "a.7z", &[("Override/a.tga", "a")]);
    let s = fx.mgr.status().expect("status");
    assert!(s.needs_unpacker.is_empty());
    assert!(!refused(&s, "a.7z"));
}

#[test]
fn a_traversal_archive_is_refused() {
    let fx = fx();
    zip(&fx, "evil.zip", &[("../evil.tga", "x")]);
    let s = fx.mgr.status().expect("status");
    assert!(matches!(s.mods[0].badges.last(), Some(Badge::Refused(r)) if r.contains("unsafe")));
    assert!(!fx.mods.parent().expect("parent").join("evil.tga").exists());
}

#[test]
fn archives_are_detected_after_extraction() {
    let fx = fx();
    zip(
        &fx,
        "pavor.zip",
        &[
            (
                "PAVOR/tslpatchdata/namespaces.ini",
                "[Namespaces]\nNamespace1=one\nNamespace2=two\n[one]\nIniName=a.ini\n[two]\nIniName=b.ini\n",
            ),
            ("PAVOR/tslpatchdata/a.ini", ""),
            ("PAVOR/tslpatchdata/b.ini", ""),
            ("PAVOR/readme.txt", "hi"),
        ],
    );
    let s = fx.mgr.status().expect("status");
    let m = &s.mods[0];
    assert_eq!(m.kind_label(), "patcher-multi");
    assert_eq!(m.entry.options, ["one"]);
    assert_eq!(m.readme_count(), 1);
    let s = fx
        .mgr
        .set_options("pavor", &["one".to_owned(), "two".to_owned()])
        .expect("options");
    assert_eq!(s.mods[0].entry.options, ["one", "two"]);
}

#[test]
fn the_mods_folder_resolves_list_then_config_then_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cfg_folder = dir.path().join("from config");
    let chosen = dir.path().join("chosen");
    fs::create_dir_all(cfg_folder.join("a/Override")).expect("mkdir");
    fs::write(cfg_folder.join("a/Override/x.tga"), "x").expect("write");
    fs::create_dir_all(chosen.join("renamed a/Override")).expect("mkdir");
    fs::write(chosen.join("renamed a/Override/x.tga"), "x").expect("write");
    let list_path = dir.path().join("config/mods.toml");
    let cache = dir.path().join("cache");

    // Nothing chosen anywhere: a distinct error the Mods page can act on.
    let none = ModManager::new(None, &cache, &list_path);
    assert!(matches!(none.mods_folder(), Err(Error::NoModsFolder)));
    assert!(matches!(none.status(), Err(Error::NoModsFolder)));

    // The configuration key is the fallback.
    let mgr = ModManager::new(Some(&cfg_folder), &cache, &list_path);
    let folder = mgr.mods_folder().expect("folder");
    assert_eq!(
        (folder.path.as_path(), folder.source),
        (cfg_folder.as_path(), FolderSource::Config)
    );
    mgr.set_options("a", &[]).expect("save the list");
    mgr.disable("a").expect("disable");

    // Choosing a folder in Cotoroid wins and is stored absolutely.
    assert!(matches!(
        mgr.set_mods_root(&dir.path().join("nope")),
        Err(Error::NotAFolder(_))
    ));
    let s = mgr.set_mods_root(&chosen).expect("choose");
    let folder = mgr.mods_folder().expect("folder");
    assert_eq!(folder.source, FolderSource::ModList);
    assert!(folder.path.is_absolute());
    assert_eq!(folder.path, std::path::absolute(&chosen).expect("abs"));
    // The same bytes under a new name keep the entry and its settings.
    assert_eq!(s.mods.len(), 1);
    assert_eq!(s.mods[0].entry.name, "renamed a");
    assert!(!s.mods[0].entry.enabled);
    let stored = ModList::load(&list_path).expect("load");
    assert_eq!(stored.mods_root.as_deref(), Some(folder.path.as_path()));

    // Even a manager without the config key now finds the chosen folder.
    let later = ModManager::new(None, &cache, &list_path);
    assert_eq!(
        later.mods_folder().expect("folder").source,
        FolderSource::ModList
    );
}

#[test]
fn a_readme_is_read_only_when_listed_and_acknowledge_clears_the_badges() {
    let fx = fx();
    put(&fx, "001 plain/Override/a.tga", "a");
    put(&fx, "001 plain/readme.txt", "hello");
    let s = fx.mgr.status().expect("status");
    let view = &s.mods[0];
    assert_eq!(view.readme_count(), 1);
    let listed = view.detection.as_ref().expect("detection").readmes[0].clone();
    assert_eq!(view.readme_text(&listed).expect("read").text, "hello");
    // A path that detection did not list cannot be read through the view.
    assert!(view.readme_text("Override/a.tga").is_err());
    assert!(view.readme_text("../../etc/passwd").is_err());

    assert_eq!(s.mods[0].badges, [Badge::New]);
    let acknowledged = fx.mgr.acknowledge().expect("acknowledge");
    assert!(acknowledged.mods[0].badges.is_empty());
    assert!(fx.mgr.list_path.exists());
}

#[test]
fn the_overview_fingerprint_follows_the_enabled_mods_and_writes_nothing() {
    let fx = fx();
    let base = fx._dir.path().join("base");
    fs::create_dir_all(base.join("override")).expect("base");
    fs::write(base.join("chitin.key"), "k").expect("key");
    put(&fx, "001 a/Override/a.tga", "a");
    put(&fx, "002 b/Override/b.tga", "b");

    let first = fx.mgr.overview(&base, None).expect("overview");
    assert!(!fx.mgr.list_path.exists(), "an overview never writes");
    assert_eq!(first.status.mods.len(), 2);
    let again = fx.mgr.overview(&base, None).expect("overview");
    assert_eq!(first.fingerprint, again.fingerprint);

    fx.mgr.disable("002").expect("disable");
    let fewer = fx.mgr.overview(&base, None).expect("overview");
    assert_ne!(first.fingerprint, fewer.fingerprint);
    fx.mgr.enable("002").expect("enable");
    let back = fx.mgr.overview(&base, None).expect("overview");
    assert_eq!(first.fingerprint, back.fingerprint);
}

fn source_zip(dir: &std::path::Path, name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    fs::create_dir_all(dir).expect("src dir");
    let path = dir.join(name);
    let mut z = zip::ZipWriter::new(fs::File::create(&path).expect("create"));
    for (n, b) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default())
            .expect("start");
        z.write_all(b.as_bytes()).expect("write");
    }
    z.finish().expect("finish");
    path
}

#[test]
fn add_archive_copies_into_the_mods_folder_and_names_it() {
    let fx = fx();
    let outside = tempfile::tempdir().expect("outside");
    let src = source_zip(
        outside.path(),
        "k1cp.zip",
        &[("tslpatchdata/changes.ini", "[Settings]\n")],
    );
    let name = fx.mgr.add_archive(&src).expect("add");
    assert_eq!(name, "k1cp.zip");
    assert!(fx.mods.join("k1cp.zip").is_file());
    assert!(src.is_file(), "the source stays");
    let s = fx.mgr.status().expect("status");
    assert_eq!(names(&s), ["k1cp.zip"]);
    // Adding the same bytes again reuses the copy.
    assert_eq!(fx.mgr.add_archive(&src).expect("again"), "k1cp.zip");
    // Different bytes under the same name are refused.
    let other_dir = outside.path().join("other");
    let other = source_zip(&other_dir, "k1cp.zip", &[("a.txt", "different")]);
    let err = fx.mgr.add_archive(&other).unwrap_err();
    assert!(matches!(err, Error::NameTaken { .. }), "{err}");
}

#[test]
fn add_archive_creates_the_folder_and_copies_a_folder_recursively() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mods = dir.path().join("not/yet/there");
    let mgr = ModManager::new(
        Some(&mods),
        &dir.path().join("cache"),
        &dir.path().join("config/mods.toml"),
    );
    let src = dir.path().join("src/plain mod");
    fs::create_dir_all(src.join("Override")).expect("mkdir");
    fs::write(src.join("Override/a.tga"), "a").expect("write");
    assert_eq!(mgr.add_archive(&src).expect("add"), "plain mod");
    assert_eq!(
        fs::read(mods.join("plain mod/Override/a.tga")).expect("copied"),
        b"a"
    );
    assert_eq!(mgr.add_archive(&src).expect("same"), "plain mod");
    fs::write(src.join("Override/a.tga"), "changed").expect("edit");
    assert!(matches!(
        mgr.add_archive(&src).unwrap_err(),
        Error::NameTaken { .. }
    ));
    // A loose file that is not an archive is not a mod.
    let note = dir.path().join("src/notes.txt");
    fs::write(&note, "n").expect("write");
    assert!(matches!(
        mgr.add_archive(&note).unwrap_err(),
        Error::NotAMod(_)
    ));
}

#[test]
fn add_archive_without_a_mods_folder_is_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mgr = ModManager::new(None, &dir.path().join("c"), &dir.path().join("m.toml"));
    let src = source_zip(dir.path(), "a.zip", &[("a.txt", "a")]);
    assert!(matches!(
        mgr.add_archive(&src).unwrap_err(),
        Error::NoModsFolder
    ));
}

#[test]
fn mod_tree_extracts_an_archive_and_returns_a_folder_as_is() {
    let fx = fx();
    zip(
        &fx,
        "p.zip",
        &[("tslpatchdata/changes.ini", "[Settings]\nx=1\n")],
    );
    put(&fx, "plain/Override/a.tga", "a");
    let tree = fx.mgr.mod_tree("p.zip").expect("tree");
    assert_eq!(
        fs::read_to_string(tree.join("tslpatchdata/changes.ini")).expect("ini"),
        "[Settings]\nx=1\n"
    );
    assert!(!tree.starts_with(&fx.mods), "extracted into the cache");
    // A unique prefix works; a folder mod is its own tree.
    assert_eq!(
        fx.mgr.mod_tree("pl").expect("folder"),
        fx.mods.join("plain")
    );
    assert!(matches!(
        fx.mgr.mod_tree("nope").unwrap_err(),
        Error::Op(ops::OpError::NotFound(_))
    ));
}

#[test]
fn add_then_tree_then_move_first() {
    let fx = fx();
    put(&fx, "a/Override/x.tga", "x");
    let outside = tempfile::tempdir().expect("outside");
    let src = source_zip(outside.path(), "z.zip", &[("tslpatchdata/changes.ini", "")]);
    let name = fx.mgr.add_archive(&src).expect("add");
    assert!(fx.mgr.mod_tree(&name).expect("tree").is_dir());
    let s = fx.mgr.move_mod(&name, Placement::First).expect("first");
    assert_eq!(names(&s), ["z.zip", "a"]);
    let s = fx.mgr.move_mod(&name, Placement::Last).expect("last");
    assert_eq!(names(&s), ["a", "z.zip"]);
}

#[test]
fn a_mod_for_the_other_game_is_warned_of_but_can_be_enabled() {
    let fx = fx();
    put(&fx, "[K1] heads/Override/a.tga", "a");
    put(&fx, "plain/Override/b.tga", "b");
    let badge = |s: &Status, i: usize| {
        s.mods[i]
            .badges
            .iter()
            .any(|b| matches!(b, Badge::OtherGame(_)))
    };
    let s = fx.mgr.status().expect("status");
    assert!(!badge(&s, 0) && !badge(&s, 1));
    let k2 = fx.mgr.clone().with_game(cotoroid_resources::GameId::K2);
    let s = k2.status().expect("status");
    let i = names(&s)
        .iter()
        .position(|n| n.starts_with("[K1]"))
        .expect("listed");
    assert!(badge(&s, i) && !badge(&s, 1 - i));
    k2.disable("[K1] heads").expect("disable");
    let s = k2.enable("[K1] heads").expect("enable");
    assert!(s.mods[i].entry.enabled);
}
