// SPDX-License-Identifier: GPL-3.0-or-later

//! Content profiles, local path configuration, game-root layout checks and the
//! resource resolver.
//!
//! This crate answers two questions without opening any game file by itself:
//!
//! 1. "Where does the owner's content live and which profile is active?"
//!    ([`config`], [`profile`], [`layout`]).
//! 2. "Which provider wins for a `(resref, type)` pair, and what did it shadow?"
//!    ([`ResourceManager`], the precedence contract of `specs/resources.md` and
//!    ADR-0007).
//!
//! Directory-backed layers are built here; KEY/BIF, ERF and RIM containers plug
//! in through [`ArchiveOpener`] (see the [`stack`] module docs), whose real
//! implementation is [`FormatsArchiveOpener`] over `cotoroid-formats`.
//! [`ResourceManager::open_profile`] opens a content profile in one call.
//! `cotoroid-formats` does not depend on this crate: it exposes raw `u16` type
//! ids and lowercased resref strings, and the archive providers (in this crate)
//! map them to [`ResourceType`]/[`ResRef`] through [`ArchiveProvider`].
//!
//! The configuration resolver is a pure function over an injected environment
//! map and home directory; [`config::process_env`] is the single thin adapter
//! that reads the real process environment.

pub mod archive;
pub mod config;
pub mod directory;
pub mod error;
pub mod fixes;
pub mod game;
pub mod layout;
pub mod manager;
pub mod memory;
pub mod opener;
pub mod overlay;
pub mod profile;
pub mod provider;
pub mod resref;
pub mod restype;
pub mod stack;

pub use archive::{ArchiveProvider, EntrySource, FileSource, MemorySource, RawEntry};
pub use config::{
    CliOverrides, ConfigError, GamePaths, INSTALLED_CONFIG_RELATIVE,
    INSTALLED_CONFIG_RELATIVE_UNIX, K2LocalPaths, LocalPaths, ResolvedConfig, ValueSource,
    developer_install, ensure_game_enabled, find_config_file, home_from_env, installed_config_file,
    installed_config_file_unix, installed_config_file_windows, is_msys_drive_path, k2_enabled,
    load_config_file, main_checkout, process_env, resolve, resolve_in,
};
pub use directory::{DirScope, DirectoryProvider};
pub use error::{Diagnostic, DiagnosticCode, ResourceError};
pub use game::{
    ClassPowerGrant, CombatTraits, CraftTraits, EffectCap, EffectCaps, Evidence, GameId,
    GameTraits, PazaakTraits, TutorialTraits, UpgradeCategory,
};
pub use layout::{
    K2_REQUIRED_DIRS, LayoutReport, ListedEntry, REQUIRED_DIRS, REQUIRED_FILES,
    check_game_root_layout, check_game_root_layout_for, find_entry_ci, list_dir, required_dirs,
};
pub use manager::{Candidate, Located, ProviderCounts, Resolved, ResourceManager, SharedProvider};
pub use memory::MemoryProvider;
pub use opener::{FormatsArchiveOpener, find_path_ci};
pub use overlay::{ModSet, Overlay, OverlayCapsuleProvider, OverlayIndex};
pub use profile::{ContentProfile, InferredEdition, ProfileId, infer_edition};
pub use provider::{
    EntryIndex, KeyParseError, ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result,
};
pub use resref::{MAX_LOOSE_NAME_LEN, MAX_RESREF_LEN, ResRef, ResRefError};
pub use restype::ResourceType;
pub use stack::{
    ArchiveOpener, BuildReport, LayerStackBuilder, ModuleProviders, ProfileSource, StackOptions,
    TextureQuality,
};
