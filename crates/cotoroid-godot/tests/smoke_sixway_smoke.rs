// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the six-way smoke path (`scripts/fx_smoke_maps.gd`, the `SIXWAY` define of
//! `shaders/fx_particle.gdshader`, `scripts/fx_particles.gd`): this writes a tiny synthetic fx-smoke
//! set (ADR-0004 section 30: `stamp.json` and `<variant>.pos|neg|mv.dds`, RGBA8, no game content), one
//! with an unknown `baker_version` and a missing folder, then runs `smoke/fx_sixway.tscn`
//! headlessly. A headless Godot has no renderer and compiles no shaders: that is
//! `shaders_compile_smoke.rs` (syntax) and the windowed look.

use crate::common;

use std::path::Path;
use std::time::Duration;

use common::{project_dir, run, setup};
use cotoroid_assets::dds::{Dds, StoredFormat, full_chain_len, level_dims};

/// A 16 x 16 RGBA8 DDS with a full mip chain: a gradient, so the file is not constant.
fn tiny_dds(seed: u8) -> Vec<u8> {
    let (width, height) = (16, 16);
    let levels = full_chain_len(width, height);
    let level = (0..levels)
        .map(|l| {
            let (w, h) = level_dims(width, height, l);
            (0..w * h)
                .flat_map(|i| {
                    let v = u8::try_from(i % 251).unwrap_or(0).wrapping_add(seed);
                    [v, v / 2, 255 - v, 255]
                })
                .collect::<Vec<u8>>()
        })
        .collect();
    Dds {
        format: StoredFormat::Rgba8,
        srgb: false,
        width,
        height,
        faces: vec![level],
    }
    .write()
    .expect("a valid DDS")
}

/// Writes a set into `dir`: `stamp.json` with `baker_version`, and the three maps of variants `a` and `b`.
fn write_set(dir: &Path, baker_version: u32) {
    std::fs::create_dir_all(dir).expect("create the set folder");
    let stamp = format!(
        "{{\"baker_version\":{baker_version},\"grid\":64,\"frames\":[8,8],\"frame_px\":2,\"mv_px\":2,\
         \"mv_range\":0.25,\"light_scale\":2.0,\"variants\":[\"a\",\"b\"],\"seed\":1}}"
    );
    std::fs::write(dir.join("stamp.json"), stamp).expect("write stamp.json");
    for (n, name) in ["a", "b"].iter().enumerate() {
        for (m, part) in ["pos", "neg", "mv"].iter().enumerate() {
            let seed = u8::try_from(n * 3 + m).unwrap_or(0) * 11;
            std::fs::write(dir.join(format!("{name}.{part}.dds")), tiny_dds(seed))
                .expect("write a map");
        }
    }
}

#[test]
fn godot_smoke_sixway_reader_and_shader_choice_pass() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let tmp = tempfile::tempdir().expect("a temporary folder");
    let good = tmp.path().join("good");
    let bad = tmp.path().join("bad");
    let missing = tmp.path().join("missing");
    write_set(&good, 1);
    write_set(&bad, 99);

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/fx_sixway.tscn")
            .arg("--")
            .arg(format!("--good={}", good.display()))
            .arg(format!("--bad={}", bad.display()))
            .arg(format!("--missing={}", missing.display())),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "Godot six-way smoke failed:\n{}",
        out.text
    );
    assert!(
        out.text.contains("FX_SMOKE_SIXWAY_OK"),
        "the smoke did not print FX_SMOKE_SIXWAY_OK:\n{}",
        out.text
    );
    assert!(
        !out.text.contains("fx_smoke_sixway FAIL"),
        "a check failed:\n{}",
        out.text
    );
    // The reports are not silent: the bad version and the missing folder each reached the log.
    assert!(
        out.text.contains("baker_version 99"),
        "the unknown baker_version was not reported:\n{}",
        out.text
    );
    assert!(
        out.text.contains("stamp.json"),
        "the missing set was not reported:\n{}",
        out.text
    );
}
