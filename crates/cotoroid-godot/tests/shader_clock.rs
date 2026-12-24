// SPDX-License-Identifier: GPL-3.0-or-later

//! The world's shaders take their time from the effects' clock (`cot_fx_time`,
//! `frontends/godot/scripts/fx_clock.gd`), which stops while the game is paused.
//! The engine's `TIME` never stops, so a shader reading it moves on through a pause.

use std::path::{Path, PathBuf};

fn shader_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the folder is readable") {
        let path = entry.expect("the entry is readable").path();
        if path.is_dir() {
            shader_files(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| e == "gdshader" || e == "gdshaderinc")
        {
            out.push(path);
        }
    }
}

/// Whether the code before any `//` comment has the word `TIME`.
fn reads_engine_time(line: &str) -> bool {
    line.split("//")
        .next()
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|word| word == "TIME")
}

#[test]
fn no_shader_file_reads_the_engine_clock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontends/godot");
    let mut files = Vec::new();
    for folder in ["scripts", "shaders"] {
        shader_files(&root.join(folder), &mut files);
    }
    assert!(!files.is_empty(), "no shader files found");
    files.sort();
    let mut found = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("the shader is readable");
        for (n, line) in text.lines().enumerate() {
            if reads_engine_time(line) {
                found.push(format!("{}:{}", file.display(), n + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "read cot_fx_time (shaders/fx_time.gdshaderinc) instead of TIME: {found:#?}"
    );
}
