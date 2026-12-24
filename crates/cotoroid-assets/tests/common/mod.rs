// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code, clippy::unwrap_used, unreachable_pub)]

//! GLB validation helpers shared by the model tests and the local T1 test.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

#[path = "../../../cotoroid-godot/tests/common/godot_start_crash.rs"]
pub mod godot_start_crash;

/// Calls `once`, which runs Godot to its end.
///
/// WORKAROUND `godot_start_crash`: a Godot that died of its own start-up race is started again.
/// Once Godot is fixed the callers run it directly.
pub fn run_godot(mut once: impl FnMut() -> Output) -> Output {
    let mut start = 1;
    loop {
        let out = once();
        let silent = out.stdout.trim_ascii().is_empty() && out.stderr.trim_ascii().is_empty();
        if !godot_start_crash::start_again(start, out.status.code(), silent) {
            return out;
        }
        start += 1;
    }
}

pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The lab that holds Godot: `KOTOR_LAB_ROOT` if set and non-empty, else the
/// `lab_root` of the checkout's own `config/local.paths.toml`, where Godot may
/// sit under `tools/godot`. `None` in a plain clone: Godot then comes from
/// `GODOT_BIN` or `PATH`.
pub fn lab_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("KOTOR_LAB_ROOT").filter(|r| !r.is_empty()) {
        return Some(PathBuf::from(root));
    }
    let file = cotoroid_resources::find_config_file(&crate_dir())?;
    let paths = cotoroid_resources::load_config_file(&file).ok()??;
    let env = cotoroid_resources::process_env();
    let home = cotoroid_resources::home_from_env(&env);
    let lab = paths.lab_root.filter(|l| !l.trim().is_empty())?;
    Some(match lab.strip_prefix('~') {
        Some(rest) => home?.join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(lab),
    })
}

fn is_godot_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !name.starts_with("godot") {
        return false;
    }
    if cfg!(windows) {
        return path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let blocked = [".exe", ".zip", ".pck", ".tpz", ".tar", ".gz", ".so", ".dll"];
        if blocked.iter().any(|suf| name.ends_with(suf)) {
            return false;
        }
        std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn prefer_console(path: PathBuf) -> PathBuf {
    let stem = path.file_stem().and_then(OsStr::to_str).unwrap_or_default();
    if cfg!(windows) && !stem.ends_with("_console") {
        let console = path.with_file_name(format!("{stem}_console.exe"));
        if console.is_file() {
            return console;
        }
    }
    path
}

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

pub fn find_godot() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("GODOT_BIN") {
        let p = PathBuf::from(&bin);
        if p.is_file() {
            return Some(prefer_console(p));
        }
        if let Some(name) = bin.to_str()
            && !name.contains(['/', '\\'])
            && let Some(found) = find_on_path(&[name])
        {
            return Some(prefer_console(found));
        }
        return None;
    }
    if let Some(root) = lab_root().map(|l| l.join("tools").join("godot"))
        && root.is_dir()
    {
        let mut found: Vec<PathBuf> = Vec::new();
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if is_godot_executable(&p) {
                    found.push(p);
                }
            }
        }
        found.sort();
        if cfg!(windows)
            && let Some(console) = found
                .iter()
                .rev()
                .find(|p| p.to_string_lossy().contains("_console"))
        {
            return Some(console.clone());
        }
        if let Some(last) = found.pop() {
            return Some(last);
        }
    }
    find_on_path(if cfg!(windows) {
        &["godot4.exe", "godot.exe", "godot4", "godot"]
    } else {
        &["godot4", "godot"]
    })
}

pub fn godot_command(godot: &Path, project_dir: &Path) -> Command {
    let home = project_dir.join(".godot-home");
    let roaming = home.join("Roaming");
    let local = home.join("Local");
    let xdg_data = home.join("xdg-data");
    let xdg_config = home.join("xdg-config");
    let xdg_cache = home.join("xdg-cache");
    for d in [&roaming, &local, &xdg_data, &xdg_config, &xdg_cache] {
        let _ = std::fs::create_dir_all(d);
    }
    let mut cmd = Command::new(godot);
    cmd.env("APPDATA", roaming)
        .env("LOCALAPPDATA", local)
        .env("XDG_DATA_HOME", xdg_data)
        .env("XDG_CONFIG_HOME", xdg_config)
        .env("XDG_CACHE_HOME", xdg_cache);
    cmd
}

/// The JSON chunk and the binary chunk of a GLB.
pub fn split_glb(glb: &[u8]) -> (Value, Vec<u8>) {
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
        glb.len()
    );
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    assert_eq!(&glb[16..20], b"JSON");
    let json: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let rest = &glb[20 + json_len..];
    let bin = if rest.is_empty() {
        Vec::new()
    } else {
        let bin_len = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        assert_eq!(&rest[4..8], b"BIN\0");
        assert_eq!(rest.len(), 8 + bin_len);
        rest[8..].to_vec()
    };
    (json, bin)
}

pub fn component_size(component_type: u64) -> usize {
    match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        _ => 4,
    }
}

pub fn type_width(t: &str) -> usize {
    match t {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" | "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        other => panic!("type {other}"),
    }
}

/// Structural validation of a GLB: the `gltf` crate parses it, every
/// accessor fits its buffer view, every view fits the buffer, and every
/// reference points at something that exists.
pub fn validate(glb: &[u8]) -> (Value, Vec<u8>) {
    gltf::Gltf::from_slice(glb).expect("the gltf crate must accept the file");
    let (json, bin) = split_glb(glb);
    let views = json["bufferViews"].as_array().cloned().unwrap_or_default();
    let accessors = json["accessors"].as_array().cloned().unwrap_or_default();
    if let Some(buffers) = json["buffers"].as_array() {
        assert_eq!(buffers.len(), 1);
        assert!(buffers[0]["byteLength"].as_u64().unwrap() as usize >= bin.len() - 3);
        assert!(buffers[0]["byteLength"].as_u64().unwrap() as usize <= bin.len());
    }
    for v in &views {
        let off = v["byteOffset"].as_u64().unwrap() as usize;
        let len = v["byteLength"].as_u64().unwrap() as usize;
        assert!(off + len <= bin.len(), "view {v} inside the buffer");
        assert_eq!(off % 4, 0, "views are 4-byte aligned");
    }
    for a in &accessors {
        let view = &views[a["bufferView"].as_u64().unwrap() as usize];
        let comp = component_size(a["componentType"].as_u64().unwrap());
        let width = type_width(a["type"].as_str().unwrap());
        let count = a["count"].as_u64().unwrap() as usize;
        assert!(count > 0);
        assert!(
            count * comp * width <= view["byteLength"].as_u64().unwrap() as usize,
            "accessor {a} inside its view"
        );
        assert_eq!(
            view["byteLength"].as_u64().unwrap() as usize,
            count * comp * width
        );
    }
    let nodes = json["nodes"].as_array().unwrap();
    for n in nodes {
        for c in n["children"].as_array().unwrap_or(&Vec::new()) {
            assert!((c.as_u64().unwrap() as usize) < nodes.len());
        }
        if let Some(m) = n["mesh"].as_u64() {
            assert!((m as usize) < json["meshes"].as_array().unwrap().len());
        }
        if let Some(s) = n["skin"].as_u64() {
            assert!((s as usize) < json["skins"].as_array().unwrap().len());
        }
    }
    for m in json["meshes"].as_array().unwrap_or(&Vec::new()) {
        for p in m["primitives"].as_array().unwrap() {
            let count_of = |ix: u64| accessors[ix as usize]["count"].as_u64().unwrap();
            let attrs = p["attributes"].as_object().unwrap();
            let vcount = count_of(attrs["POSITION"].as_u64().unwrap());
            for (_, a) in attrs {
                assert_eq!(
                    count_of(a.as_u64().unwrap()),
                    vcount,
                    "attribute counts agree"
                );
            }
            let idx = &accessors[p["indices"].as_u64().unwrap() as usize];
            assert_eq!(idx["count"].as_u64().unwrap() % 3, 0);
            let view = &views[idx["bufferView"].as_u64().unwrap() as usize];
            let off = view["byteOffset"].as_u64().unwrap() as usize;
            for k in 0..idx["count"].as_u64().unwrap() as usize {
                let i = u16::from_le_bytes(bin[off + 2 * k..off + 2 * k + 2].try_into().unwrap());
                assert!(u64::from(i) < vcount, "indices stay inside the vertices");
            }
            assert!(
                (p["material"].as_u64().unwrap() as usize)
                    < json["materials"].as_array().unwrap().len()
            );
        }
    }
    for a in json["animations"].as_array().unwrap_or(&Vec::new()) {
        let samplers = a["samplers"].as_array().unwrap();
        for s in samplers {
            let input = &accessors[s["input"].as_u64().unwrap() as usize];
            let output = &accessors[s["output"].as_u64().unwrap() as usize];
            assert_eq!(input["count"], output["count"], "one output per key");
            assert!(input.get("min").is_some() && input.get("max").is_some());
            assert_eq!(input["type"], "SCALAR");
            assert_eq!(s["interpolation"], "LINEAR");
        }
        for c in a["channels"].as_array().unwrap() {
            assert!((c["sampler"].as_u64().unwrap() as usize) < samplers.len());
            assert!((c["target"]["node"].as_u64().unwrap() as usize) < nodes.len());
        }
    }
    for s in json["skins"].as_array().unwrap_or(&Vec::new()) {
        let joints = s["joints"].as_array().unwrap().len();
        let ibm = &accessors[s["inverseBindMatrices"].as_u64().unwrap() as usize];
        assert_eq!(ibm["count"].as_u64().unwrap() as usize, joints);
        assert_eq!(ibm["type"], "MAT4");
    }
    (json, bin)
}

pub fn read_f32s(json: &Value, bin: &[u8], accessor: u64) -> Vec<f32> {
    let a = &json["accessors"][accessor as usize];
    let v = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let off = v["byteOffset"].as_u64().unwrap() as usize;
    let n = a["count"].as_u64().unwrap() as usize * type_width(a["type"].as_str().unwrap());
    (0..n)
        .map(|k| f32::from_le_bytes(bin[off + 4 * k..off + 4 * k + 4].try_into().unwrap()))
        .collect()
}

pub fn read_u16s(json: &Value, bin: &[u8], accessor: u64) -> Vec<u16> {
    let a = &json["accessors"][accessor as usize];
    let v = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let off = v["byteOffset"].as_u64().unwrap() as usize;
    let n = a["count"].as_u64().unwrap() as usize * type_width(a["type"].as_str().unwrap());
    (0..n)
        .map(|k| u16::from_le_bytes(bin[off + 2 * k..off + 2 * k + 2].try_into().unwrap()))
        .collect()
}

/// Imports each GLB in one headless Godot process per chunk and returns one
/// `glb_smoke:` line per input, in input order. Starting Godot costs more than
/// the import, so batching is what keeps the whole-module tests fast.
pub fn godot_import_batch(
    godot: &std::path::Path,
    project_dir: &std::path::Path,
    glbs: &[std::path::PathBuf],
) -> Vec<String> {
    use std::process::Stdio;

    std::fs::create_dir_all(project_dir.join("models")).unwrap();
    std::fs::create_dir_all(project_dir.join("textures")).unwrap();
    std::fs::write(
        project_dir.join("project.godot"),
        "config_version=5\n\n[application]\nconfig/name=\"glb_smoke\"\n",
    )
    .unwrap();
    std::fs::write(project_dir.join("glb_batch.gd"), BATCH_SCRIPT).unwrap();

    // Chunked to stay under the Windows command-line length limit.
    let mut lines = Vec::new();
    for chunk in glbs.chunks(40) {
        let output = run_godot(|| {
            godot_command(godot, project_dir)
                .args(["--headless", "--path"])
                .arg(project_dir)
                .args(["--script", "res://glb_batch.gd", "--"])
                .args(chunk)
                .current_dir(project_dir)
                .stdin(Stdio::null())
                .output()
                .unwrap()
        });
        let stdout = String::from_utf8_lossy(&output.stdout);
        let got: Vec<String> = stdout
            .lines()
            .filter(|l| l.starts_with("glb_smoke:"))
            .map(str::to_owned)
            .collect();
        assert_eq!(
            got.len(),
            chunk.len(),
            "Godot reported {} of {} models:\nstdout:\n{stdout}\nstderr:\n{}",
            got.len(),
            chunk.len(),
            String::from_utf8_lossy(&output.stderr)
        );
        lines.extend(got);
    }
    lines
}

/// `glb_smoke.gd` looped over every argument; a failed model prints a
/// `glb_smoke: load failed` line instead of quitting, so the caller can name it.
const BATCH_SCRIPT: &str = r#"extends SceneTree

func _count(node: Node, counts: Dictionary) -> void:
	counts["nodes"] += 1
	if node is MeshInstance3D and node.mesh != null:
		counts["meshes"] += 1
		counts["surfaces"] += node.mesh.get_surface_count()
	if node is Skeleton3D:
		counts["skeletons"] += 1
	if node is AnimationPlayer:
		counts["animations"] += node.get_animation_list().size()
	for child in node.get_children():
		_count(child, counts)

func _initialize() -> void:
	for path in OS.get_cmdline_user_args():
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		var start_us := Time.get_ticks_usec()
		var err := doc.append_from_file(path, state)
		if err != OK:
			print("glb_smoke: load failed %d" % err)
			continue
		var root := doc.generate_scene(state)
		var elapsed_us := Time.get_ticks_usec() - start_us
		if root == null:
			print("glb_smoke: no scene")
			continue
		var counts := {"nodes": 0, "meshes": 0, "surfaces": 0, "skeletons": 0, "animations": 0}
		_count(root, counts)
		print("glb_smoke: nodes=%d meshes=%d surfaces=%d skeletons=%d animations=%d gltf_nodes=%d gltf_meshes=%d time_us=%d" % [
			counts["nodes"], counts["meshes"], counts["surfaces"], counts["skeletons"],
			counts["animations"], state.get_nodes().size(), state.get_meshes().size(), elapsed_us])
		root.free()
	quit(0)
"#;
