// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]
//! A profile whose models and textures are made from the game's own files
//! (ADR-0072). The choice is for the whole program, so this is one test in a
//! program of its own.

use std::fs;
use std::path::Path;

use cotoroid_assets::convert::Progress;
use cotoroid_formats::bif::Bif;
use cotoroid_formats::key::{KeyBifEntry, KeyFile};
use cotoroid_formats::mdl::synthetic::{SynNode, SyntheticModel};
use cotoroid_frontend::game_files;
use cotoroid_frontend::session::{
    ProfileSession, has_base_cache, open_profile_only, resolve_config, texture_alpha_test,
    texture_file,
};
use cotoroid_resources::ProfileId;

fn tga(width: u16) -> Vec<u8> {
    let mut file = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    file.extend(width.to_le_bytes());
    file.extend([4, 0, 24, 0x20]);
    file.extend((0..usize::from(width) * 4 * 3).map(|n| (n % 251) as u8));
    file
}

fn install(root: &Path) {
    let game = root.join("game");
    for folder in ["data", "modules", "Override"] {
        fs::create_dir_all(game.join(folder)).unwrap();
    }
    let bif = Bif::default().to_bytes_as(0).unwrap();
    fs::write(game.join("data/a.bif"), &bif).unwrap();
    let key = KeyFile {
        bifs: vec![KeyBifEntry {
            file_size: u32::try_from(bif.len()).unwrap(),
            name: "data\\a.bif".into(),
            drives: 1,
        }],
        ..KeyFile::default()
    };
    fs::write(game.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
    let mut door = SyntheticModel::new("door");
    door.add(SynNode::dummy("geo", Some(0)));
    let (mdl, mdx) = door.build();
    fs::write(game.join("Override/door.mdl"), mdl).unwrap();
    fs::write(game.join("Override/door.mdx"), mdx).unwrap();
    fs::write(game.join("Override/small.tga"), tga(8)).unwrap();
    fs::write(game.join("Override/large.tga"), tga(1024)).unwrap();
    let folder = |name: &str| serde_json::json!(root.join(name));
    let paths = [
        format!("lab_root = {}", folder("lab")),
        format!("private_root = {}", folder("private")),
        format!("vanilla_reference = {}", folder("game")),
        format!("cache_root = {}", folder("caches")),
        "content_profile = \"k1-vanilla\"".to_owned(),
    ];
    fs::write(root.join("paths.toml"), paths.join("\n")).unwrap();
}

#[test]
fn a_profile_opens_without_an_asset_cache_and_follows_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    install(root);
    let paths = root.join("paths.toml");
    let caches = root.join("caches");
    let open = || open_profile_only(Some(&paths), root, "");
    assert!(open().is_err(), "the asset cache is not built");
    assert!(!has_base_cache(&caches, ProfileId::K1Vanilla));

    game_files::use_live_assets(true);
    assert!(has_base_cache(&caches, ProfileId::K1Vanilla));
    let before: ProfileSession = open().unwrap();
    assert_eq!(before.models.len(), 1);
    let door = game_files::read(&before.models["door"]).unwrap();
    assert_eq!(&door[..4], b"glTF");
    // As a model names it.
    let named = before.cache_dir.join("models/../textures/small.dds");
    let small = texture_file(&before.cache_dir, "Small").unwrap();
    assert!(game_files::read(&named).unwrap() == game_files::read(&small).unwrap());
    assert_eq!(texture_file(&before.cache_dir, "nothing"), None);
    assert_eq!(texture_alpha_test(&before.cache_dir, "small"), Some(0.0));
    assert!(!small.exists() && !caches.exists(), "nothing was written");

    let config = resolve_config(Some(&paths), root, "").unwrap();
    let prepare = || game_files::prepare(&config, ProfileId::K1Vanilla, &Progress::new()).unwrap();
    let (note, encoder) = prepare();
    assert!(note.starts_with("1 models, 1 large textures (1 converted now); 0 failed."));
    assert!(encoder.is_some());
    assert_eq!(prepare().1, None, "it is there already");

    // Another file is other content, and what was open goes on.
    fs::write(root.join("game/Override/second.tga"), tga(8)).unwrap();
    let after = open().unwrap();
    assert_ne!(after.cache_dir, before.cache_dir);
    assert!(texture_file(&after.cache_dir, "second").is_some());
    assert_eq!(texture_file(&before.cache_dir, "second"), None);
    let large = texture_file(&after.cache_dir, "large").unwrap();
    assert!(game_files::read(&large).is_ok());
    assert!(before.cache_dir.is_dir());
    prepare();
    assert!(!before.cache_dir.is_dir(), "only the present list is kept");
}
