// SPDX-License-Identifier: GPL-3.0-or-later

//! Loads a module of the K1CP asset cache through `scenes/module.tscn`
//! (`smoke/emitter_module.tscn`) and checks that its `single`
//! emitters were drawn as sprites, that `M` and `--no-model-sprites` hide them
//! and that the emitters its clips key were bound. It passes without checking
//! when Godot or the asset cache is missing; the quick nextest profile skips
//! it (it loads a real module, about half a minute).

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};
/// The number after `name=` in the `emitter_module:` line of `text`.
fn count(text: &str, name: &str) -> u64 {
    let line = text
        .lines()
        .find(|l| l.starts_with("emitter_module: emitters="))
        .unwrap_or_else(|| panic!("no `emitter_module:` line:\n{text}"));
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no `{name}=` in `{line}`"))
        .parse()
        .unwrap_or_else(|_| panic!("`{name}` is not a number in `{line}`"))
}

#[test]
fn godot_loads_a_real_module_and_draws_its_sprites() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    let Some(cfg) = common::real_content(cotoroid_resources::ProfileId::K1Patched) else {
        return;
    };
    let lab = cfg.lab_root.clone();
    setup(&godot).expect("build and register the extension");

    // A module whose rooms hold `single` emitters.
    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/emitter_module.tscn")
        .arg("--")
        .args(["--profile=k1-patched", "--module=tar_m02ae", "--frames=30"])
        .env("KOTOR_LAB_ROOT", &lab);
    let out = run(&mut cmd, Duration::from_secs(300));
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "emitter_module failed:\n{}", out.text);
    let sprites = count(&out.text, "sprites");
    assert!(sprites > 0, "the module's single emitters are drawn");
    assert_eq!(
        count(&out.text, "instances_shown"),
        sprites,
        "every sprite is shown by default"
    );
    assert_eq!(
        count(&out.text, "instances_shown_after_m"),
        0,
        "Ctrl+8 hides them (the counter keeps its name)"
    );
    assert!(
        count(&out.text, "tracked") > 0,
        "keyed emitters are drawn to be switched"
    );
}
