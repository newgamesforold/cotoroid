// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0006 float policy conformance.
//!
//! Checks:
//!
//! 1. no non-test source file of a simulation crate calls a banned float
//!    method (`sin`, `atan2`, `powf`, `mul_add`, ...). This is a token scan
//!    that backs up the clippy `disallowed-methods` entries, which only run
//!    when someone runs clippy;
//! 2. `clippy.toml` still lists every banned method for `f32` and `f64`;
//! 3. `cotoroid-protocol` (the determinism-hash input) mentions no `f32`/`f64`;
//! 4. the public quantisation helper behaves as the ADR specifies, checked
//!    against an independent integer-only reference implementation.
//!
//! # Allowlist
//!
//! A line may opt out with a trailing `// float-policy: allow(<reason>)`
//! comment, or a whole file can be listed in [`ALLOWED_FILES`] (empty today).
//! Either needs a reason in review; ADR-0006 says why exceptions are rare.
//! `cotoroid-formats` is not scanned at all: it mirrors file contents and is
//! allowed floats (but not transcendentals in state paths, which it has none
//! of). Frontends and test code are likewise out of scope.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_core::{MAX_ABS_COORD_MM, quantise_mm};

/// Float methods that are not IEEE basic operations (ADR-0006). `sqrt`, `abs`,
/// `floor`-style rounding and comparisons are deliberately not listed.
const BANNED_METHODS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "asinh", "acosh",
    "atanh", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log", "log2", "log10", "powf", "powi",
    "cbrt", "hypot", "sin_cos", "mul_add",
];

/// Simulation crates whose non-test sources are scanned. Crates that do not
/// exist yet are skipped silently.
const SCANNED_CRATES: &[&str] = &[
    "cotoroid-core",
    "cotoroid-protocol",
    "cotoroid-resources",
    "cotoroid-save",
    "cotoroid-ncs",
    "cotoroid-rules",
];

/// Whole files (paths relative to `crates/`, `/`-separated) exempt from the
/// scan. Empty: add an entry only with an ADR-0006 follow-up.
const ALLOWED_FILES: &[&str] = &[];

const LINE_MARKER: &str = "float-policy: allow(";

fn crates_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Replaces comments and string/char literals with spaces, keeping newlines and
/// every other byte offset, so findings keep their line numbers.
fn blank_comments_and_strings(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for byte in &mut out[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = b[i..]
                    .iter()
                    .position(|&c| c == b'\n')
                    .map_or(b.len(), |p| i + p);
                blank(&mut out, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 0usize;
                let mut j = i;
                while j < b.len() {
                    if b[j] == b'/' && b.get(j + 1) == Some(&b'*') {
                        depth += 1;
                        j += 2;
                    } else if b[j] == b'*' && b.get(j + 1) == Some(&b'/') {
                        depth -= 1;
                        j += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        j += 1;
                    }
                }
                blank(&mut out, i, j);
                i = j;
            }
            b'r' if matches!(b.get(i + 1), Some(b'"' | b'#'))
                && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) =>
            {
                let hashes = b[i + 1..].iter().take_while(|&&c| c == b'#').count();
                if b.get(i + 1 + hashes) == Some(&b'"') {
                    let mut closing = vec![b'"'];
                    closing.extend(std::iter::repeat_n(b'#', hashes));
                    let body = i + 2 + hashes;
                    let end = b[body..]
                        .windows(closing.len())
                        .position(|w| w == closing.as_slice())
                        .map_or(b.len(), |p| body + p + closing.len());
                    blank(&mut out, i, end);
                    i = end;
                } else {
                    i += 1;
                }
            }
            b'"' => {
                let mut j = i + 1;
                while j < b.len() && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let end = (j + 1).min(b.len());
                blank(&mut out, i, end);
                i = end;
            }
            b'\'' => {
                // A char literal ('x', '\n', '"') versus a lifetime ('a).
                let close = if b.get(i + 1) == Some(&b'\\') {
                    i + 3
                } else {
                    i + 2
                };
                if b.get(close) == Some(&b'\'') {
                    blank(&mut out, i, close + 1);
                    i = close + 1;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Blanks every `#[cfg(test)]` item (module, function, use) in already-stripped
/// source, by brace matching.
fn blank_cfg_test_items(stripped: &str) -> String {
    const ATTR: &str = "#[cfg(test)]";
    let mut out = stripped.as_bytes().to_vec();
    let mut search_from = 0;
    while let Some(rel) = stripped[search_from..].find(ATTR) {
        let start = search_from + rel;
        let after = start + ATTR.len();
        let bytes = stripped.as_bytes();
        let mut j = after;
        // The item ends at the first `;` (e.g. `use`) or at its matching `}`.
        while j < bytes.len() && bytes[j] != b'{' && bytes[j] != b';' {
            j += 1;
        }
        let mut end = j;
        if bytes.get(j) == Some(&b'{') {
            let mut depth = 0usize;
            let mut k = j;
            while k < bytes.len() {
                match bytes[k] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            end = k;
        }
        let end = (end + 1).min(bytes.len());
        for byte in &mut out[start..end] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        search_from = end;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// One banned call found by [`scan_source`].
#[derive(Debug, PartialEq, Eq)]
struct Finding {
    line: usize,
    method: &'static str,
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Finds banned float method calls in `source`, ignoring comments, string
/// literals, `#[cfg(test)]` items and lines carrying the allow marker.
///
/// Matches `.name(` (any whitespace allowed between the tokens) and the path
/// forms `f32::name` / `f64::name`.
fn scan_source(source: &str) -> Vec<Finding> {
    let code = blank_cfg_test_items(&blank_comments_and_strings(source));
    let original_lines: Vec<&str> = source.lines().collect();
    let mut findings = Vec::new();
    for (index, line) in code.lines().enumerate() {
        if original_lines
            .get(index)
            .is_some_and(|l| l.contains(LINE_MARKER))
        {
            continue;
        }
        let bytes = line.as_bytes();
        for &method in BANNED_METHODS {
            let mut from = 0;
            while let Some(rel) = line[from..].find(method) {
                let at = from + rel;
                let end = at + method.len();
                from = end;
                if end < bytes.len() && is_ident_byte(bytes[end]) {
                    continue; // longer identifier, e.g. `sinh` vs `sin`
                }
                let before = line[..at].trim_end();
                let after = line[end..].trim_start();
                let as_method = before.ends_with('.') && after.starts_with('(');
                let as_path = (before.ends_with("f32::") || before.ends_with("f64::"))
                    && (after.starts_with('(')
                        || after.is_empty()
                        || after.starts_with([',', ')', ';']));
                if as_method || as_path {
                    findings.push(Finding {
                        line: index + 1,
                        method,
                    });
                }
            }
        }
    }
    findings
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn simulation_crates_use_no_banned_float_methods() {
    let crates = crates_dir();
    let mut scanned_files = 0usize;
    let mut violations = Vec::new();
    for name in SCANNED_CRATES {
        let src = crates.join(name).join("src");
        if !src.is_dir() {
            continue; // planned crate that does not exist yet
        }
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        for file in files {
            let rel = file
                .strip_prefix(&crates)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            if ALLOWED_FILES.contains(&rel.as_str()) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&file) else {
                violations.push(format!("{rel}: unreadable or not UTF-8"));
                continue;
            };
            scanned_files += 1;
            for f in scan_source(&text) {
                violations.push(format!(
                    "{rel}:{}: banned float method `{}`",
                    f.line, f.method
                ));
            }
        }
    }
    assert!(
        scanned_files >= 5,
        "scan looks vacuous: only {scanned_files} files scanned under {}",
        crates.display()
    );
    assert!(
        violations.is_empty(),
        "ADR-0006 float policy violations (see docs/adr/0006-determinism-and-float-policy.md):\n{}",
        violations.join("\n")
    );
}

/// True when `source` (outside comments, strings and `#[cfg(test)]` items)
/// mentions the type `f32` or `f64`.
fn mentions_float_type(source: &str) -> bool {
    let code = blank_cfg_test_items(&blank_comments_and_strings(source));
    let bytes = code.as_bytes();
    ["f32", "f64"].iter().any(|ty| {
        code.match_indices(ty).any(|(at, _)| {
            let end = at + ty.len();
            let left_ok = at == 0 || !is_ident_byte(bytes[at - 1]);
            let right_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
            left_ok && right_ok
        })
    })
}

#[test]
fn protocol_crate_has_no_float_types() {
    // The determinism hash is computed over protocol types (ADR-0006, decision
    // 4): no `f32`/`f64` may appear in them.
    let src = crates_dir().join("cotoroid-protocol").join("src");
    assert!(src.is_dir(), "{} missing", src.display());
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(!files.is_empty());
    for file in files {
        let text = fs::read_to_string(&file).expect("protocol source readable");
        assert!(
            !mentions_float_type(&text),
            "{} mentions f32/f64 outside tests (ADR-0006)",
            file.display()
        );
    }
    assert!(mentions_float_type("pub struct P { x: f32 }"));
    assert!(mentions_float_type("fn f() -> f64 { 0.0 }"));
    assert!(!mentions_float_type(
        "// f32 in a comment\nstruct F32Like; let s = \"f64\";"
    ));
    assert!(!mentions_float_type(
        "#[cfg(test)]\nmod t { fn f(x: f32) {} }"
    ));
}

#[test]
fn scanner_detects_violations_and_respects_exemptions() {
    let bad = "fn f(x: f32) -> f32 {\n    x.sin() + x . powf(2.0)\n}\n";
    let found = scan_source(bad);
    assert_eq!(
        found,
        vec![
            Finding {
                line: 2,
                method: "sin"
            },
            Finding {
                line: 2,
                method: "powf"
            },
        ]
    );
    // Path call forms.
    assert_eq!(scan_source("let y = f64::atan2(a, b);\n").len(), 1);
    assert_eq!(scan_source("let g = f32::cos;\n").len(), 1);
    // `ln` must not match `ln_1p`'s prefix incorrectly, nor `sinh` match `sin`.
    let f = scan_source("a.sinh(); b.ln_1p();\n");
    let methods: Vec<&str> = f.iter().map(|x| x.method).collect();
    assert_eq!(methods, vec!["sinh", "ln_1p"]);
    // Allowed: basic operations, user-defined names, comments, strings, tests.
    let fine = r##"
        // x.sin() in a comment
        /* nested /* y.cos() */ still comment */
        fn g(x: f32) -> f32 { x.sqrt() + x.abs() + sin(x) + self.log_level() }
        const S: &str = "x.tan()";
        const R: &str = r#"z.exp()"#;
        const C: char = '"';
        fn h() { let _ = x.sin; }
        #[cfg(test)]
        mod tests {
            fn t(x: f32) -> f32 { x.sin() + f32::cos(x) }
        }
        fn after(x: f32) -> f32 { x.sqrt() }
    "##;
    assert_eq!(scan_source(fine), Vec::new(), "false positives");
    // A violation after a test module is still found.
    let after =
        "#[cfg(test)]\nmod tests { fn t() { 1.0f32.sin(); } }\nfn bad(x: f32) -> f32 { x.exp() }\n";
    assert_eq!(
        scan_source(after),
        vec![Finding {
            line: 3,
            method: "exp"
        }]
    );
    // Line-level allow marker.
    let allowed = "let y = x.sin(); // float-policy: allow(display only, ADR-0006)\n";
    assert_eq!(scan_source(allowed), Vec::new());
}

#[test]
fn clippy_toml_still_bans_every_listed_method() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../clippy.toml");
    let text = fs::read_to_string(&path).expect("clippy.toml readable");
    // Each entry is a one-line inline table: `{ path = "f32::sin", reason = "..." }`.
    let entry = |want: &str| -> Option<&str> {
        let needle = format!("path = \"{want}\"");
        text.lines()
            .map(str::trim)
            .find(|l| !l.starts_with('#') && l.contains(&needle))
    };
    let mut missing = Vec::new();
    for ty in ["f32", "f64"] {
        for method in BANNED_METHODS {
            let want = format!("{ty}::{method}");
            match entry(&want) {
                None => missing.push(format!("{want} (absent)")),
                Some(line) if !line.contains("ADR-0006") => {
                    missing.push(format!("{want} (reason must cite ADR-0006)"));
                }
                Some(_) => {}
            }
        }
    }
    assert!(
        missing.is_empty(),
        "clippy.toml disallowed-methods lost ADR-0006 entries: {missing:?}"
    );
    // The pre-existing wall-clock bans must survive too.
    assert!(entry("std::time::SystemTime::now").is_some());
    assert!(entry("std::time::Instant::now").is_some());
}

// --- Quantisation helper -------------------------------------------------

/// Independent reference for `quantise_mm`: pure integer arithmetic on the
/// float's bit pattern, no float operations at all.
fn reference_quantise_mm(value: f32) -> i32 {
    const MAX: u128 = 1_000_000_000;
    let bits = value.to_bits();
    let negative = bits >> 31 == 1;
    let exp_field = (bits >> 23) & 0xff;
    let frac = u128::from(bits & 0x7f_ffff);
    if exp_field == 0xff {
        return if frac != 0 {
            0 // NaN
        } else if negative {
            -(MAX as i32)
        } else {
            MAX as i32
        };
    }
    let (mantissa, scale) = if exp_field == 0 {
        (frac, -149i32)
    } else {
        (frac | (1 << 23), exp_field as i32 - 150)
    };
    // |value| * 1000 = mantissa * 1000 * 2^scale
    let n = mantissa * 1000;
    let magnitude = if scale >= 0 {
        if n == 0 {
            0
        } else if scale >= 40 {
            MAX
        } else {
            (n << scale).min(MAX)
        }
    } else {
        let shift = (-scale) as u32;
        if shift >= 100 {
            0
        } else {
            let q = n >> shift;
            let rem = n & ((1u128 << shift) - 1);
            let half = 1u128 << (shift - 1);
            let rounded = if rem > half || (rem == half && q % 2 == 1) {
                q + 1
            } else {
                q
            };
            rounded.min(MAX)
        }
    };
    let magnitude = magnitude as i32;
    if negative { -magnitude } else { magnitude }
}

#[test]
fn quantise_matches_integer_reference_on_a_wide_sweep() {
    // Every 8191st bit pattern covers all exponents, both signs, NaN and inf.
    let mut checked = 0u32;
    let mut bits = 0u32;
    loop {
        let v = f32::from_bits(bits);
        assert_eq!(
            quantise_mm(v),
            reference_quantise_mm(v),
            "bits {bits:#010x}"
        );
        checked += 1;
        match bits.checked_add(8191) {
            Some(next) => bits = next,
            None => break,
        }
    }
    assert!(checked > 500_000);
    // Special values.
    for v in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        f32::MIN,
        0.0,
        -0.0,
    ] {
        assert_eq!(quantise_mm(v), reference_quantise_mm(v));
    }
}

#[test]
fn quantise_matches_reference_on_every_sixteenth_of_a_metre() {
    // Odd multiples of 1/16 m are exact ties (62.5 mm steps): the half-even
    // rule is exercised, not just the nearest-integer rule.
    let mut ties = 0u32;
    for k in -2_000_000i32..=2_000_000 {
        let v = k as f32 / 16.0;
        let got = quantise_mm(v);
        assert_eq!(got, reference_quantise_mm(v), "k = {k}");
        if k % 2 != 0 {
            ties += 1;
        }
    }
    assert!(ties > 0);
}

#[test]
fn quantise_spec_properties() {
    assert_eq!(quantise_mm(f32::NAN), 0);
    assert_eq!(quantise_mm(f32::INFINITY), MAX_ABS_COORD_MM as i32);
    assert_eq!(quantise_mm(f32::NEG_INFINITY), -(MAX_ABS_COORD_MM as i32));
    assert_eq!(quantise_mm(1.0), 1000);
    assert_eq!(quantise_mm(-0.0), 0);
    // Half-even on exact ties.
    assert_eq!(quantise_mm(0.0625), 62);
    assert_eq!(quantise_mm(0.1875), 188);
    assert_eq!(quantise_mm(-0.0625), -62);
    // Symmetry and monotonicity on a dense grid around the origin.
    let mut previous = i32::MIN;
    for k in -100_000i32..=100_000 {
        let v = k as f32 / 4096.0;
        let q = quantise_mm(v);
        assert_eq!(quantise_mm(-v), -q, "symmetry at {v}");
        assert!(q >= previous, "monotonic at {v}");
        previous = q;
    }
    // Idempotent in the sense that re-quantising a quantised metre value
    // (mm / 1000 as f32) never moves it by more than one mm.
    for mm in [-123_456i32, -1, 0, 1, 7, 999, 1000, 54_321, 999_999] {
        let again = quantise_mm(mm as f32 / 1000.0);
        assert!((again - mm).abs() <= 1, "{mm} -> {again}");
    }
    // Quantisation is a pure function of the bits.
    assert_eq!(quantise_mm(0.3), quantise_mm(0.3));
}

/// ADR-0049 decision 4: the real minigames' state holds no `f32` or `f64`.
/// Only `assets.rs` and `compile.rs` (the quantisation boundary) and the
/// conversion helpers of `fixed.rs` may name one; `standin.rs` is outside
/// `play/` and frozen. The routine boundary is `script/minigame_play_routines.rs`.
#[test]
fn the_real_minigames_name_no_float_type_outside_the_quantisation_boundary() {
    const BOUNDARY: &[&str] = &["assets.rs", "compile.rs", "fixed.rs"];
    let dir = crates_dir().join("cotoroid-core/src/minigame/play");
    let mut scanned = 0;
    for entry in fs::read_dir(&dir).expect("play/ readable") {
        let path = entry.expect("entry").path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        if path.extension().and_then(|e| e.to_str()) != Some("rs")
            || BOUNDARY.contains(&name.as_str())
        {
            continue;
        }
        let text = fs::read_to_string(&path).expect("source readable");
        let code = blank_comments_and_strings(&text);
        // Test modules may use floats to build fixtures; they begin at the
        // last `#[cfg(test)]`.
        let code = code.split("#[cfg(test)]").next().unwrap_or_default();
        let floats = code
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|t| *t == "f32" || *t == "f64")
            .count();
        assert_eq!(floats, 0, "{name} names a float type");
        scanned += 1;
    }
    assert!(scanned >= 5, "the scan found play/ ({scanned} files)");
}
