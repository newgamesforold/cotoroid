// SPDX-License-Identifier: GPL-3.0-or-later

//! `release keygen|sign|verify`: the signing key of Cotoroid's releases
//! (ADR-0061 amendment 7). The game installs an update only when the
//! release's `SHA256SUMS.txt` carries a signature by the key whose public half
//! is built in (`config/release-key.pub`).
//!
//! `keygen` writes the secret key to a folder outside every Git checkout and
//! prints the public line; `sign` writes `<file>.sig`; `verify` checks a list
//! and its signature against the built-in key (or `--public`), as the game
//! does, so a release never ships a signature the game refuses.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_setup::update::{self, ReleaseKey};

/// Arguments of `release`.
#[derive(Debug, Args)]
pub struct ReleaseArgs {
    #[command(subcommand)]
    command: ReleaseCommand,
}

#[derive(Debug, Subcommand)]
enum ReleaseCommand {
    /// Make a new signing key pair: the secret into `--out`, the public line printed.
    Keygen {
        /// The folder for `release-key.secret`; never inside a Git checkout.
        #[arg(long)]
        out: PathBuf,
    },
    /// Sign a checksum list: writes `<file>.sig`.
    Sign {
        /// The `SHA256SUMS.txt` to sign.
        file: PathBuf,
        /// The secret key file `keygen` wrote.
        #[arg(long)]
        key: PathBuf,
    },
    /// Check a checksum list and its `.sig` against the built-in key, as the game does.
    Verify {
        /// The `SHA256SUMS.txt`; its signature is `<file>.sig`.
        file: PathBuf,
        /// A public key (64 hex digits) instead of the built-in one.
        #[arg(long)]
        public: Option<String>,
    },
}

/// The secret key file's name.
pub const SECRET_NAME: &str = "release-key.secret";

fn inside_checkout(dir: &Path) -> Option<PathBuf> {
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(dir)
    };
    abs.ancestors()
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Runs `release`.
///
/// # Errors
/// When a file cannot be read or written, a key is malformed or a signature
/// does not verify.
pub fn run(args: &ReleaseArgs) -> anyhow::Result<ExitCode> {
    match &args.command {
        ReleaseCommand::Keygen { out } => keygen(out),
        ReleaseCommand::Sign { file, key } => {
            let secret = fs::read_to_string(key)
                .with_context(|| format!("cannot read the secret key {}", key.display()))?;
            let sums = fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
            let sig = update::sign(&sums, &secret)?;
            let out = sig_path(file);
            fs::write(&out, sig).with_context(|| format!("cannot write {}", out.display()))?;
            println!("wrote {}", out.display());
            Ok(ExitCode::SUCCESS)
        }
        ReleaseCommand::Verify { file, public } => {
            let key = match public {
                Some(k) => ReleaseKey::from_file_text(k)?,
                None => ReleaseKey::built_in()?,
            };
            let sums = fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
            let sig_file = sig_path(file);
            let sig = fs::read(&sig_file)
                .with_context(|| format!("cannot read {}", sig_file.display()))?;
            update::verify_sums(&sums, &sig, &key)?;
            println!("{}: signature good (key {})", file.display(), key.to_hex());
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn sig_path(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".sig");
    PathBuf::from(name)
}

fn keygen(out: &Path) -> anyhow::Result<ExitCode> {
    if let Some(repo) = inside_checkout(out) {
        bail!(
            "{} is inside the Git checkout {}: keep the secret key outside every repository",
            out.display(),
            repo.display()
        );
    }
    fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let path = out.join(SECRET_NAME);
    if path.exists() {
        bail!(
            "{} exists; a new key would orphan every release signed with it",
            path.display()
        );
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow::anyhow!("no random bytes: {e}"))?;
    let (secret, public) = update::key_pair(seed);
    write_secret(&path, &format!("{secret}\n"))?;
    println!("secret key: {}", path.display());
    println!("public key (put this line in config/release-key.pub in place of `none`):");
    println!("{public}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(unix)]
fn write_secret(path: &Path, text: &str) -> anyhow::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    f.write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(not(unix))]
fn write_secret(path: &Path, text: &str) -> anyhow::Result<()> {
    use std::io::Write as _;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    f.write_all(text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keygen_refuses_a_folder_inside_a_checkout() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        let out = dir.path().join("keys");
        assert!(keygen(&out).is_err());
        assert!(!out.join(SECRET_NAME).exists());
    }

    #[test]
    fn a_made_key_signs_a_list_that_verifies_and_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("keys");
        assert_eq!(keygen(&out).unwrap(), ExitCode::SUCCESS);
        assert!(
            keygen(&out).is_err(),
            "a second keygen must not replace the key"
        );
        let secret = fs::read_to_string(out.join(SECRET_NAME)).unwrap();
        let sums = dir.path().join("SHA256SUMS.txt");
        fs::write(&sums, format!("{}  a.exe\n", "0".repeat(64))).unwrap();
        let done = run(&ReleaseArgs {
            command: ReleaseCommand::Sign {
                file: sums.clone(),
                key: out.join(SECRET_NAME),
            },
        })
        .unwrap();
        assert_eq!(done, ExitCode::SUCCESS);
        // The public half, re-derived from the secret, verifies the signature.
        let seed: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&secret.trim()[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let (_, public) = update::key_pair(seed.try_into().unwrap());
        let done = run(&ReleaseArgs {
            command: ReleaseCommand::Verify {
                file: sums.clone(),
                public: Some(public),
            },
        })
        .unwrap();
        assert_eq!(done, ExitCode::SUCCESS);
        let (_, other) = update::key_pair([1u8; 32]);
        assert!(
            run(&ReleaseArgs {
                command: ReleaseCommand::Verify {
                    file: sums,
                    public: Some(other),
                },
            })
            .is_err()
        );
    }
}
