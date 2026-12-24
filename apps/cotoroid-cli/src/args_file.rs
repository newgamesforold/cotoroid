// SPDX-License-Identifier: GPL-3.0-or-later

//! `--args-file PATH`: the arguments of a long run from a file, one per line.
//! The canonical chain outgrew what Windows lets a command line hold (32 KB).

use std::ffi::OsString;

use anyhow::{Context, bail};

/// The arguments with each `--args-file PATH` replaced by the lines of the file,
/// in place. A line is one argument as it stands; empty lines are skipped.
///
/// # Errors
///
/// `--args-file` with no path, or a file that cannot be read.
pub fn expand(args: impl IntoIterator<Item = OsString>) -> anyhow::Result<Vec<OsString>> {
    let mut out = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--args-file" {
            let Some(path) = args.next() else {
                bail!("--args-file needs a path");
            };
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.to_string_lossy()))?;
            out.extend(
                text.lines()
                    .map(|l| l.trim_end_matches('\r'))
                    .filter(|l| !l.is_empty())
                    .map(OsString::from),
            );
        } else {
            out.push(arg);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_file_takes_the_place_of_the_flag_line_by_line() {
        let dir = std::env::temp_dir().join(format!("args_file_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "--move\n\nafter:prev+1:1,2 3\r\n").unwrap();
        let got = expand(vec![
            OsString::from("x"),
            OsString::from("--args-file"),
            path.clone().into_os_string(),
            OsString::from("y"),
        ])
        .unwrap();
        assert_eq!(got, os(&["x", "--move", "after:prev+1:1,2 3", "y"]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_path_or_file_is_an_error() {
        assert!(expand(os(&["x", "--args-file"])).is_err());
        assert!(expand(os(&["--args-file", "no/such/file"])).is_err());
    }

    #[test]
    fn other_arguments_pass_through() {
        assert_eq!(expand(os(&["a", "b"])).unwrap(), os(&["a", "b"]));
    }
}
