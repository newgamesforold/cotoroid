// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid's own saves (ADR-0031): the container ([`container`]) and the
//! payload encoding ([`csb`]). What goes in the payload is the core's
//! business (`cotoroid_core::world_save`); this crate reads, writes and
//! checks the file, as it does for original saves (ADR-0008), without
//! knowing the world's types.

pub mod csb;

pub mod container;

pub mod runs;

pub use container::{
    EXTENSION, FORMAT_VERSION, MAGIC, NativeError, NativeHeader, NativeSave, OriginStart,
    PAYLOAD_ENCODING, RunOrigin, SavedCharacter, SavedClass, Thumbnail, rfc3339_utc,
};
pub use csb::{CsbError, CsbValue};
