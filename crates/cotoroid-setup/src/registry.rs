// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only registry access behind a trait, so discovery is testable.
//!
//! Key text is given exactly as it is looked up: a caller that wants the 32-bit
//! view names `WOW6432Node` in the key. No view flags are set.

use std::collections::{BTreeMap, BTreeSet};

/// A registry hive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hive {
    /// `HKEY_CURRENT_USER`.
    CurrentUser,
    /// `HKEY_LOCAL_MACHINE`.
    LocalMachine,
}

/// Read-only registry.
pub trait Registry {
    /// A string value (`REG_SZ` or `REG_EXPAND_SZ`, not expanded), or `None`
    /// when the key or value is missing or of another type.
    fn string(&self, hive: Hive, key: &str, value: &str) -> Option<String>;

    /// Names of the direct subkeys of `key`, empty when it is missing.
    fn subkeys(&self, hive: Hive, key: &str) -> Vec<String>;
}

/// The real registry (Windows only, read only).
#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsRegistry;

#[cfg(windows)]
impl Registry for WindowsRegistry {
    fn string(&self, hive: Hive, key: &str, value: &str) -> Option<String> {
        crate::sys::reg_string(hive, key, value)
    }

    fn subkeys(&self, hive: Hive, key: &str) -> Vec<String> {
        crate::sys::reg_subkeys(hive, key)
    }
}

/// An in-memory registry for tests. Names compare ignoring case.
#[derive(Debug, Default, Clone)]
pub struct FakeRegistry {
    values: BTreeMap<(Hive, String, String), String>,
    keys: BTreeSet<(Hive, String)>,
}

fn norm_key(key: &str) -> String {
    key.trim_matches('\\').to_lowercase()
}

impl FakeRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a string value, creating the key.
    pub fn set(&mut self, hive: Hive, key: &str, value: &str, data: &str) {
        self.add_key(hive, key);
        self.values.insert(
            (hive, norm_key(key), value.to_lowercase()),
            data.to_string(),
        );
    }

    /// Creates a key (and so makes it appear as a subkey of its parent).
    pub fn add_key(&mut self, hive: Hive, key: &str) {
        self.keys.insert((hive, key.trim_matches('\\').to_string()));
    }
}

impl Registry for FakeRegistry {
    fn string(&self, hive: Hive, key: &str, value: &str) -> Option<String> {
        self.values
            .get(&(hive, norm_key(key), value.to_lowercase()))
            .cloned()
    }

    fn subkeys(&self, hive: Hive, key: &str) -> Vec<String> {
        let prefix = format!("{}\\", norm_key(key));
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (h, k) in &self.keys {
            if *h != hive || k.len() <= prefix.len() || !k.is_char_boundary(prefix.len()) {
                continue;
            }
            if k[..prefix.len()].to_lowercase() != prefix {
                continue;
            }
            let rest = &k[prefix.len()..];
            let first = rest.split('\\').next().unwrap_or(rest);
            if !first.is_empty() && seen.insert(first.to_lowercase()) {
                out.push(first.to_string());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_values_and_subkeys() {
        let mut r = FakeRegistry::new();
        r.set(Hive::LocalMachine, r"SOFTWARE\A\One", "Path", r"C:\one");
        r.set(
            Hive::LocalMachine,
            r"SOFTWARE\A\Two\Deep",
            "path",
            r"C:\two",
        );
        assert_eq!(
            r.string(Hive::LocalMachine, r"software\a\one", "PATH"),
            Some(r"C:\one".into())
        );
        assert_eq!(r.string(Hive::CurrentUser, r"SOFTWARE\A\One", "Path"), None);
        assert_eq!(
            r.subkeys(Hive::LocalMachine, r"SOFTWARE\A"),
            vec!["One".to_string(), "Two".to_string()]
        );
        assert!(r.subkeys(Hive::LocalMachine, r"SOFTWARE\B").is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn real_registry_reads_a_missing_key_as_none() {
        let r = WindowsRegistry;
        assert_eq!(
            r.string(Hive::CurrentUser, r"Software\CotoroidNoSuchKey", "x"),
            None
        );
        assert!(
            r.subkeys(Hive::CurrentUser, r"Software\CotoroidNoSuchKey")
                .is_empty()
        );
    }
}
