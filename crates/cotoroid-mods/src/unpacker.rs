// SPDX-License-Identifier: GPL-3.0-or-later

//! What to tell a player whose system has no tool for `.7z` and `.rar` mods.
//!
//! `.zip` mods are read without one. The others need a libarchive tar
//! ([`crate::archive::find_tar`]). Windows and Cotoroid's Linux package have
//! one; a build from source on Linux uses the system's, which many
//! distributions do not install by default.

use std::path::Path;

/// How to get the missing tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackerAdvice {
    /// What is wrong and what to do, for the player.
    pub text: String,
    /// The command that installs it, when the system is one we know.
    pub command: Option<&'static str>,
}

/// The value of `key` in an `os-release` file, without quotes.
fn field<'a>(os_release: &'a str, key: &str) -> &'a str {
    os_release
        .lines()
        .filter_map(|l| l.trim().split_once('='))
        .find(|(k, _)| *k == key)
        .map_or("", |(_, v)| v.trim_matches(['"', '\'']))
}

/// The command that installs `bsdtar` on the Linux system `os_release`
/// describes. `ostree` is an image-based system (Bazzite, Silverblue), whose
/// packages are layered with `rpm-ostree` and need a restart.
#[must_use]
pub fn install_command(os_release: &str, ostree: bool) -> Option<&'static str> {
    if ostree {
        return Some("rpm-ostree install bsdtar");
    }
    let id = field(os_release, "ID");
    let like = field(os_release, "ID_LIKE");
    std::iter::once(id)
        .chain(like.split_whitespace())
        .find_map(|name| match name {
            "debian" | "ubuntu" => Some("sudo apt install libarchive-tools"),
            "fedora" => Some("sudo dnf install bsdtar"),
            "suse" | "opensuse" => Some("sudo zypper install bsdtar"),
            "arch" => Some("sudo pacman -S libarchive"),
            _ => None,
        })
}

/// The advice for `count` mods on a Linux system.
#[must_use]
pub fn linux_advice(count: usize, os_release: &str, ostree: bool) -> UnpackerAdvice {
    let command = install_command(os_release, ostree);
    let what = opening(count);
    let how = match (command, ostree) {
        (Some(_), true) => {
            "Run this in a terminal, restart the computer, then switch the mods on here:"
        }
        (Some(_), false) => "Run this in a terminal, press Refresh, then switch the mods on:",
        (None, _) => {
            "Install it with your package manager (the package is often called bsdtar or libarchive-tools), press Refresh, then switch the mods on."
        }
    };
    UnpackerAdvice {
        text: format!("{what} .7z and .rar files need bsdtar, which is not installed. {how}"),
        command,
    }
}

/// The advice for `count` mods on Windows, which ships the tool.
#[must_use]
pub fn windows_advice(count: usize) -> UnpackerAdvice {
    UnpackerAdvice {
        text: format!(
            "{} Windows opens .7z and .rar files with its own tar.exe, which is missing here. Unpack each one into a folder of its own in the mods folder, then press Refresh.",
            opening(count)
        ),
        command: None,
    }
}

fn opening(count: usize) -> String {
    if count == 1 {
        "1 mod cannot be opened yet.".to_owned()
    } else {
        format!("{count} mods cannot be opened yet.")
    }
}

/// The advice for `count` mods on this system.
#[must_use]
pub fn advice(count: usize) -> UnpackerAdvice {
    if cfg!(windows) {
        return windows_advice(count);
    }
    let os_release = ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    linux_advice(count, &os_release, Path::new("/run/ostree-booted").exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_known_system_gets_its_own_command() {
        for (release, command) in [
            ("ID=fedora\n", Some("sudo dnf install bsdtar")),
            (
                "NAME=x\nID=debian\n",
                Some("sudo apt install libarchive-tools"),
            ),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
                Some("sudo apt install libarchive-tools"),
            ),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                Some("sudo zypper install bsdtar"),
            ),
            (
                "ID=cachyos\nID_LIKE=arch\n",
                Some("sudo pacman -S libarchive"),
            ),
            ("ID=nixos\n", None),
            ("", None),
        ] {
            assert_eq!(install_command(release, false), command, "{release:?}");
        }
    }

    #[test]
    fn an_image_based_system_layers_the_package_and_restarts() {
        let a = linux_advice(2, "ID=bazzite\nID_LIKE=\"fedora\"\n", true);
        assert_eq!(a.command, Some("rpm-ostree install bsdtar"));
        assert!(a.text.starts_with("2 mods cannot"));
        assert!(a.text.contains("restart the computer"));
    }

    #[test]
    fn an_unknown_system_is_told_the_package_names() {
        let a = linux_advice(1, "ID=nixos\n", false);
        assert_eq!(a.command, None);
        assert!(a.text.starts_with("1 mod cannot"));
        assert!(a.text.contains("bsdtar or libarchive-tools"));
    }
}
