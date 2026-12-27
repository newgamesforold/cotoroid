// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code, unreachable_pub)]

//! Shared by the headless-Godot test binaries: the child-process runner and the
//! one-time "build the extension and let Godot register it" step.
//!
//! nextest runs every test in its own process, so tests from different binaries
//! can start at once on a fresh checkout. [`setup`] therefore holds a file lock
//! while it builds and imports, so exactly one process does the work and the
//! rest wait for it, instead of each racing Godot's slow first import.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

pub const POLL: Duration = Duration::from_millis(50);

pub fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn project_dir() -> PathBuf {
    // <repo>/crates/cotoroid-godot -> <repo>/frontends/godot
    crate_dir()
        .parent()
        .and_then(Path::parent)
        .expect("crate lives two levels below the repo root")
        .join("frontends")
        .join("godot")
}

/// `<target>/debug` of the running test binary: `<target>/debug/deps/x.exe`, or
/// from Cargo 1.101 on `<target>/debug/build/<crate>/<hash>/out/x.exe`.
pub fn debug_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("test executable path");
    exe.ancestors()
        .find(|dir| {
            dir.file_name()
                .is_some_and(|name| name == "deps" || name == "build")
        })
        .and_then(Path::parent)
        .expect("test binary lives in target/<profile>/deps or build")
        .to_path_buf()
}

/// The home folders the Godot children of the tests use: `<target>/<profile>/godot-test-home`,
/// with `Roaming`, `Local` (Windows) and `xdg-data`, `xdg-config`, `xdg-cache` (Unix) in it.
pub fn test_home() -> PathBuf {
    debug_dir().join("godot-test-home")
}

/// Where Godot writes `user://` data under [`test_home`].
pub fn test_user_data_root() -> PathBuf {
    if cfg!(windows) {
        test_home().join("Roaming")
    } else {
        test_home().join("xdg-data")
    }
}

/// A `Command` that runs `godot` with its own `APPDATA`/`LOCALAPPDATA` (Windows)
/// and `XDG_DATA_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME` (Unix) ([`test_home`]).
/// So a test never shares Godot's user folder (`user://`: settings, logs, the shader cache) with
/// the installed game or a developer's own runs, and never finds the installed game's configuration
/// (`installed_config_file`). A test that sets any variable itself later wins.
/// The checkout's own `config/local.paths.toml` is found as before.
pub fn godot_command(godot: impl AsRef<OsStr>) -> Command {
    let home = test_home();
    let roaming = home.join("Roaming");
    let local = home.join("Local");
    let xdg_data = home.join("xdg-data");
    let xdg_config = home.join("xdg-config");
    let xdg_cache = home.join("xdg-cache");
    for dir in [&roaming, &local, &xdg_data, &xdg_config, &xdg_cache] {
        std::fs::create_dir_all(dir).expect("create the Godot test home");
    }
    let mut cmd = Command::new(godot);
    cmd.env("APPDATA", roaming)
        .env("LOCALAPPDATA", local)
        .env("XDG_DATA_HOME", xdg_data)
        .env("XDG_CONFIG_HOME", xdg_config)
        .env("XDG_CACHE_HOME", xdg_cache);
    cmd
}

/// The lab root a developer configured (`KOTOR_LAB_ROOT`, else `lab_root` in
/// the checkout's `config/local.paths.toml`), where Godot may sit under
/// `tools/godot`. `None` in a plain clone: a checkout is never a lab
/// (ADR-0061 amendment 9), so Godot then comes from `GODOT_BIN` or `PATH`.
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

/// The configuration a test with real content may use: the checkout's own
/// `config/local.paths.toml` (or its main checkout's), never the per-user
/// configuration of an installed copy, so a test run cannot read or write a
/// player's caches and saves (ADR-0061 amendment 9). `None`, with a
/// `SKIPPED` note, when the checkout has no such file.
pub fn developer_config(profile: &str) -> Option<cotoroid_resources::ResolvedConfig> {
    let Some(file) = cotoroid_resources::find_config_file(&crate_dir()) else {
        eprintln!("SKIPPED: no config/local.paths.toml names an install for {profile}");
        return None;
    };
    match cotoroid_godot::session::resolve_config(Some(&file), &crate_dir(), profile) {
        Ok(cfg) => Some(cfg),
        Err(e) => {
            eprintln!("SKIPPED: {}: {e}", file.display());
            None
        }
    }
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

/// Finds the Godot binary via `GODOT_BIN`, `<lab>/tools/godot/`, or `PATH`.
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
        && let Ok(versions) = std::fs::read_dir(root)
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for version in versions.flatten() {
            let Ok(files) = std::fs::read_dir(version.path()) else {
                continue;
            };
            candidates.extend(
                files
                    .flatten()
                    .map(|f| f.path())
                    .filter(|p| is_godot_executable(p)),
            );
        }
        candidates.sort();
        if cfg!(windows)
            && let Some(console) = candidates
                .iter()
                .rev()
                .find(|p| p.to_string_lossy().contains("_console"))
        {
            return Some(console.clone());
        }
        if let Some(last) = candidates.pop() {
            return Some(last);
        }
    }
    find_on_path(if cfg!(windows) {
        &["godot4.exe", "godot.exe", "godot4", "godot"]
    } else {
        &["godot4", "godot"]
    })
}

/// Whether a windowed Godot instance can open a display server on this host.
pub fn has_display_server() -> bool {
    if cfg!(windows) {
        return true;
    }
    std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

pub mod godot_start_crash;

pub struct Output {
    pub status: Option<i32>,
    pub text: String,
}

/// Runs `cmd` with a timeout (no wall-clock reads: counts polling intervals).
///
/// WORKAROUND `godot_start_crash`: a Godot that died of its own start-up race is started again.
/// Once Godot is fixed this is `run_once` alone.
pub fn run(cmd: &mut Command, timeout: Duration) -> Output {
    let mut start = 1;
    loop {
        let out = run_once(cmd, timeout);
        if !godot_start_crash::start_again(start, out.status, out.text.trim().is_empty()) {
            return out;
        }
        start += 1;
    }
}

fn run_once(cmd: &mut Command, timeout: Duration) -> Output {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn child process");
    let mut out = child.stdout.take().expect("piped stdout");
    let mut err = child.stderr.take().expect("piped stderr");
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err.read_to_end(&mut buf);
        buf
    });
    let polls = timeout.as_millis() / POLL.as_millis();
    let mut status = None;
    let mut timed_out = true;
    for _ in 0..polls {
        if let Some(s) = child.try_wait().expect("poll child") {
            status = s.code();
            timed_out = false;
            break;
        }
        std::thread::sleep(POLL);
    }
    if timed_out {
        let _ = child.kill();
        let _ = child.wait();
    }
    let mut text = String::from_utf8_lossy(&out_reader.join().unwrap_or_default()).into_owned();
    text.push_str(&String::from_utf8_lossy(
        &err_reader.join().unwrap_or_default(),
    ));
    if timed_out {
        text.push_str("\n<timed out>\n");
    }
    Output { status, text }
}

/// The `dest_files` of the project's `*.import` files (outside `.godot/`) that do
/// not exist yet: an interrupted import leaves some of them unwritten.
fn missing_imports(project: &Path) -> Vec<String> {
    fn walk(dir: &Path, project: &Path, missing: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                if path.file_name() != Some(OsStr::new(".godot")) {
                    walk(&path, project, missing);
                }
                continue;
            }
            if path.extension() != Some(OsStr::new("import")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                let Some(list) = line.strip_prefix("dest_files=") else {
                    continue;
                };
                for dest in list.split('"').filter_map(|s| s.strip_prefix("res://")) {
                    if !project.join(dest).is_file() {
                        missing.push(dest.to_owned());
                    }
                }
            }
        }
    }
    let mut missing = Vec::new();
    walk(project, project, &mut missing);
    missing
}

/// Builds the cdylib and lets Godot register the extension, once per machine
/// per checkout: once per process via the `OnceLock`, and across the processes
/// nextest starts via the file lock.
pub fn setup(godot: &Path) -> Result<(), String> {
    static SETUP: OnceLock<Result<(), String>> = OnceLock::new();
    SETUP
        .get_or_init(|| {
            // Held until the end of this closure; the OS also drops it if the
            // process dies, so a killed test cannot wedge the others.
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(debug_dir().join("cotoroid-godot-setup.lock"))
                .map_err(|e| format!("open the setup lock: {e}"))?;
            lock.lock()
                .map_err(|e| format!("take the setup lock: {e}"))?;

            // tooling/merge-gate.sh builds the extension once before the tests and sets
            // COTOROID_GODOT_PREBUILT, so the ~150 Godot tests (one process each) do not
            // each run a no-op `cargo build` one at a time under this lock.
            let prebuilt = std::env::var_os("COTOROID_GODOT_PREBUILT").is_some_and(|v| v == "1");
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let build = if prebuilt {
                Output {
                    status: Some(0),
                    text: String::new(),
                }
            } else {
                run(
                    Command::new(cargo)
                        .args(["build", "-p", "cotoroid-godot"])
                        .current_dir(crate_dir()),
                    Duration::from_secs(900),
                )
            };
            if build.status != Some(0) {
                return Err(format!(
                    "cargo build -p cotoroid-godot failed (is a Godot editor holding the DLL open?):\n{}",
                    build.text
                ));
            }
            let dll = debug_dir().join("cotoroid_godot.dll");
            if cfg!(windows) && !dll.is_file() {
                return Err(format!("expected {} after the build", dll.display()));
            }
            let so = debug_dir().join("libcotoroid_godot.so");
            if cfg!(target_os = "linux") && !so.is_file() {
                return Err(format!("expected {} after the build", so.display()));
            }
            // A fresh project needs one import pass so `.godot/extension_list.cfg`
            // exists; without it the extension is not loaded for plain runs.
            // Godot 4.7.2 on Windows crashed (SIGSEGV, exit 139) at the end of
            // the *first* import of a project that contains this extension,
            // after it has already written its output. So success is judged by
            // the file existing, not by the exit status.
            let project = project_dir();
            let registered = || project.join(".godot").join("extension_list.cfg").is_file();
            if !registered() {
                let import = run(
                    godot_command(godot)
                        .args(["--headless", "--path"])
                        .arg(&project)
                        .arg("--import"),
                    Duration::from_secs(180),
                );
                if !registered() {
                    return Err(format!(
                        "godot --import did not register the extension (exit {:?}):\n{}",
                        import.status, import.text
                    ));
                }
                if import.status != Some(0) {
                    eprintln!(
                        "note: godot --import exited with {:?} after writing .godot/ (known first-import crash)",
                        import.status
                    );
                }
            }
            // That crash can come before the imported resources are all written
            // (the UI font was left as a `.tmp`, and every scene then logged
            // `ERROR: Failed loading resource` for the project font). A second
            // import is not a first import: it finishes the job and exits cleanly.
            let missing = missing_imports(&project);
            if !missing.is_empty() {
                let import = run(
                    godot_command(godot)
                        .args(["--headless", "--path"])
                        .arg(&project)
                        .arg("--import"),
                    Duration::from_secs(180),
                );
                let still = missing_imports(&project);
                if !still.is_empty() {
                    return Err(format!(
                        "godot --import left imported resources missing {still:?} (exit {:?}):\n{}",
                        import.status, import.text
                    ));
                }
            }
            Ok(())
        })
        .clone()
}

/// The resolved configuration of a profile with real content, for the tests
/// that need the player's install and its asset cache. `None`, with a
/// `SKIPPED` note, when there is no configuration or no install (as in CI).
/// An install whose asset cache is missing is a failure, not a skip: the
/// cache is named as the frontend names it (`<cache_root>/<profile>/assets`),
/// and the message says how to build it.
pub fn real_content(
    profile: cotoroid_resources::ProfileId,
) -> Option<cotoroid_resources::ResolvedConfig> {
    let name = profile.to_string();
    let cfg = developer_config(&name)?;
    let install = cfg.install_root(profile);
    if !install.is_dir() {
        eprintln!("SKIPPED: no {name} install at {}", install.display());
        return None;
    }
    let latest = cotoroid_assets::cache::CacheLayout::new(&cfg.cache_root, &name, "").latest_path();
    assert!(
        latest.is_file(),
        "the {name} install is at {} but its asset cache is not ({} is missing): \
         build it with `cargo run --release -p cotoroid-cli -- --profile {name} assets build --all`",
        install.display(),
        latest.display()
    );
    Some(cfg)
}
