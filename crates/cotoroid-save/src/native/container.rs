// SPDX-License-Identifier: GPL-3.0-or-later

//! The Cotoroid save file (ADR-0031 decision 3, ADR-0068, `specs/saves.md`
//! section 13): a fixed prefix, a JSON header anyone can read, the payload,
//! an optional thumbnail, and a digest over everything before it.
//!
//! ```text
//! offset      size  field
//! 0           16    magic "COTOROID-SAVE" and three zero bytes
//! 16          4     format version (u32 LE), FORMAT_VERSION
//! 20          4     header length H (u32 LE), at most MAX_HEADER_BYTES
//! 24          H     header: one UTF-8 JSON object (NativeHeader)
//! 24+H        8     stored payload length P (u64 LE), at most MAX_PAYLOAD_BYTES
//! 32+H        P     the payload: one zstd frame (ADR-0060) of CSB (`csb`),
//!                   the core's save body
//! 32+H+P      4     thumbnail length T (u32 LE), 0 for none, at most
//!                   MAX_THUMBNAIL_BYTES
//! 36+H+P      T     the thumbnail: one PNG image (ADR-0031 amendment 48)
//! 36+H+P+T    32    SHA-256 of bytes 0 .. 36+H+P+T
//! ```
//!
//! The header's `payload_bytes` and `payload_sha256` describe the
//! decompressed CSB. Only format 3 is read: a file of an older format was
//! written before the public release and is refused (`pre-release:<format>`,
//! ADR-0068); one of a newer format is refused as `unsupported-version`.
//!
//! A file is **untrusted input** (a save may come from anywhere): the size
//! is checked before the read, every length before it is used, and nothing
//! panics. Errors carry a stable code ([`NativeError::code`]).

use std::fmt;
use std::io::{Read as _, Write as _};
use std::path::Path;

use cotoroid_resources::GameId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::digest::to_hex;

/// The first 16 bytes of every Cotoroid save.
pub const MAGIC: [u8; 16] = *b"COTOROID-SAVE\0\0\0";
/// The format this build reads and writes: the public baseline (ADR-0068).
/// Formats 1 and 2 were written before the public release and are refused.
pub const FORMAT_VERSION: u32 = 3;
/// The compression of the payload.
pub const PAYLOAD_COMPRESSION: &str = "zstd";
/// The zstd level (ADR-0060 decision 1).
pub const ZSTD_LEVEL: i32 = 6;
/// The zstd window: 2^27 bytes, with long-distance matching.
pub const ZSTD_WINDOW_LOG: u32 = 27;
/// The payload encoding.
pub const PAYLOAD_ENCODING: &str = "csb1";
/// Largest header.
pub const MAX_HEADER_BYTES: usize = 1 << 20;
/// Largest payload.
pub const MAX_PAYLOAD_BYTES: usize = 256 << 20;
/// Largest thumbnail.
pub const MAX_THUMBNAIL_BYTES: usize = 1 << 20;
/// Largest thumbnail side, in pixels.
pub const MAX_THUMBNAIL_SIDE: u32 = 1024;
/// The only thumbnail format.
pub const THUMBNAIL_FORMAT: &str = "png";
/// Largest file: the prefix, the largest header, payload and thumbnail, the
/// digest.
pub const MAX_FILE_BYTES: usize =
    24 + MAX_HEADER_BYTES + 8 + MAX_PAYLOAD_BYTES + 4 + MAX_THUMBNAIL_BYTES + 32;
/// The file name extension the CLI and Godot use.
pub const EXTENSION: &str = "cotsav";

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The header: what a reader can know without decoding the payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeHeader {
    /// [`FORMAT_VERSION`] (also in the fixed prefix; the two must agree).
    pub format_version: u32,
    /// The payload encoding ([`PAYLOAD_ENCODING`]).
    pub payload_encoding: String,
    /// How the payload is stored ([`PAYLOAD_COMPRESSION`]).
    pub payload_compression: String,
    /// The save schema version of the payload (ADR-0068): what migrations
    /// follow.
    pub schema_version: u32,
    /// The protocol version of the build that wrote the save. Informational:
    /// nothing is refused or migrated by it (ADR-0068).
    pub protocol_version: u32,
    /// What wrote the file (`cotoroid-core <version>`; informational).
    pub writer: String,
    /// The game the world is of (`k1` or `k2`).
    pub game: GameId,
    /// The content profile the world ran on (`k1-patched`, `k2-patched`,
    /// …, or a tool's name for synthetic content).
    pub profile: String,
    /// The applied mod-set fingerprint (full SHA-256) of a save made on a
    /// modded profile (ADR-0054 decision 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_set: Option<String>,
    /// The content fingerprint (lowercase hex SHA-256; ADR-0031 decision 3).
    pub content_fingerprint: String,
    /// The current module (lowercase; empty for a world without one).
    pub module: String,
    /// The current area (lowercase; empty for a world without one).
    pub area: String,
    /// The tick the world had reached.
    pub tick: u64,
    /// How the run began (ADR-0031 amendment 48). What happened to it since
    /// is in the debug section's run history.
    pub origin: RunOrigin,
    /// The modules kept from earlier transitions, by name.
    pub kept_modules: Vec<String>,
    /// The determinism hash of the snapshot at `tick` (no events): the
    /// restored world must give it again.
    pub snapshot_hash: String,
    /// The payload's length.
    pub payload_bytes: u64,
    /// The payload's SHA-256 (lowercase hex).
    pub payload_sha256: String,
    /// (ADR-0067) The main character when the world was saved, for a list of
    /// saves; absent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<SavedCharacter>,
    /// (ADR-0067) The `payload_sha256` of the save the run went on from: the
    /// last one it loaded or wrote. Absent for the first save of a new game.
    /// Informational: nothing is checked against it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// When the save was written, as RFC 3339 UTC (`2026-12-17T14:03:09Z`).
    /// The frontend writes it; the simulation never reads it. Absent from a
    /// tool's save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<String>,
    /// The run's play time when the save was written, in whole seconds, as
    /// the frontend counts it. Informational. Absent from a tool's save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_seconds: Option<u64>,
    /// The thumbnail after the payload; absent when the file has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<Thumbnail>,
}

/// How a run began (ADR-0031 amendment 48).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOrigin {
    /// The start.
    #[serde(flatten)]
    pub start: OriginStart,
    /// How many times the run went on as a new run since: brought forward
    /// onto other content, or migrated from an older schema. Each one is in
    /// the debug section's run history.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub continued: u32,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's signature")]
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Where a run started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum OriginStart {
    /// A new game: the module's content and the player made for it.
    Content {
        /// The player spec (ADR-0019), its canonical JSON object; absent for
        /// the default player.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        player: Option<serde_json::Value>,
    },
    /// An original save (ADR-0021).
    OriginalSave {
        /// The save's content hash (ADR-0021 decision 5).
        sha256: String,
        /// The save's `LASTMODULE` (lowercase).
        module: String,
    },
    /// A tool's world (tests, synthetic content, a scripted start).
    Tool {
        /// The tool's name for it.
        name: String,
    },
}

impl Default for RunOrigin {
    /// A new game with the default player.
    fn default() -> Self {
        Self::content(None)
    }
}

impl RunOrigin {
    /// A new game with `player` (its canonical JSON text, ADR-0019); `None`,
    /// or text that is not a JSON object, for the default player.
    #[must_use]
    pub fn content(player: Option<&str>) -> Self {
        let player = player
            .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
            .filter(serde_json::Value::is_object);
        Self {
            start: OriginStart::Content { player },
            continued: 0,
        }
    }

    /// A run started from an original save.
    #[must_use]
    pub fn original_save(sha256: &str, module: &str) -> Self {
        Self {
            start: OriginStart::OriginalSave {
                sha256: sha256.to_owned(),
                module: module.to_owned(),
            },
            continued: 0,
        }
    }

    /// A tool's world.
    #[must_use]
    pub fn tool(name: &str) -> Self {
        Self {
            start: OriginStart::Tool {
                name: name.to_owned(),
            },
            continued: 0,
        }
    }

    /// The same start, gone on as a new run once more (brought forward or
    /// migrated).
    #[must_use]
    pub fn continued(&self) -> Self {
        Self {
            start: self.start.clone(),
            continued: self.continued.saturating_add(1),
        }
    }

    /// The name of the character the run was started with (the character
    /// creator's), if any.
    #[must_use]
    pub fn player_name(&self) -> Option<String> {
        let OriginStart::Content {
            player: Some(spec), ..
        } = &self.start
        else {
            return None;
        };
        let name = spec.get("name")?;
        let part = |key: &str| name.get(key).and_then(|v| v.as_str()).unwrap_or("").trim();
        let full = format!("{} {}", part("first"), part("last"));
        let full = full.trim();
        (!full.is_empty()).then(|| full.to_owned())
    }

    /// The run-header text of the start (ADR-0021 decision 5), as the CLI
    /// and Godot print it at the start of a run. A run that went on is
    /// marked, so a replay never claims the saved run's identity.
    #[must_use]
    pub fn header_line(&self) -> String {
        let start = match &self.start {
            OriginStart::Content { player: None } => "run header: start content".to_owned(),
            OriginStart::Content { player: Some(spec) } => {
                format!("run header: start content; run header: player spec {spec}")
            }
            OriginStart::OriginalSave { sha256, module } => {
                format!("run header: start save sha256:{sha256} module {module}")
            }
            OriginStart::Tool { name } => format!("run header: start tool {name}"),
        };
        if self.continued == 0 {
            start
        } else {
            format!("{start} | continued {}", self.continued)
        }
    }
}

/// The main character as a save's header tells it (ADR-0067).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCharacter {
    /// The full name (empty: not named).
    #[serde(default)]
    pub name: String,
    /// The classes in the order taken.
    #[serde(default)]
    pub classes: Vec<SavedClass>,
}

/// One class of the main character.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedClass {
    /// The row of `classes.2da`.
    pub class: i32,
    /// The levels taken in it.
    pub level: i16,
}

impl SavedCharacter {
    /// The character level: the levels of every class.
    #[must_use]
    pub fn level(&self) -> i32 {
        self.classes.iter().map(|c| i32::from(c.level)).sum()
    }
}

/// The thumbnail after the payload (ADR-0031 amendment 48).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumbnail {
    /// The image format ([`THUMBNAIL_FORMAT`]).
    pub format: String,
    /// Its width, in pixels.
    pub width: u32,
    /// Its height, in pixels.
    pub height: u32,
    /// Its length, in bytes.
    pub bytes: u64,
    /// Its SHA-256 (lowercase hex).
    pub sha256: String,
}

/// The current time as [`NativeHeader::saved_at`] writes it, from seconds
/// since 1970-01-01 UTC (the caller reads the clock; this does not).
#[must_use]
pub fn rfc3339_utc(unix_seconds: u64) -> String {
    let days = unix_seconds / 86_400;
    let rest = unix_seconds % 86_400;
    // Civil date from days since the epoch (Howard Hinnant's algorithm).
    let z = i64::try_from(days).unwrap_or(i64::MAX / 2) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// A parsed Cotoroid save file: the header, the payload and the thumbnail,
/// all checked against the digests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeSave {
    /// The header.
    pub header: NativeHeader,
    /// The payload.
    pub payload: Vec<u8>,
    /// The thumbnail's bytes (a PNG); `None` when the save has none.
    pub thumbnail: Option<Vec<u8>>,
    /// The file digest (lowercase hex).
    pub file_sha256: String,
}

/// Why a Cotoroid save could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NativeError {
    /// The file could not be read or written (the message names the
    /// operation, not the content).
    Io(String),
    /// Larger than [`MAX_FILE_BYTES`], or a part larger than its limit.
    TooLarge {
        /// Which part.
        part: &'static str,
        /// Its size.
        bytes: u64,
        /// The limit.
        limit: u64,
    },
    /// Fewer bytes than the layout needs.
    Truncated {
        /// What was being read.
        part: &'static str,
    },
    /// The first 16 bytes are not [`MAGIC`].
    BadMagic,
    /// (ADR-0068) A save of a format before [`FORMAT_VERSION`]: written by a
    /// build from before the public release, which this build does not read.
    PreRelease {
        /// The file's format version.
        found: u32,
    },
    /// A format newer than this build's.
    UnsupportedVersion {
        /// The file's version.
        found: u32,
        /// The version this build reads.
        supported: u32,
    },
    /// The header is not the expected JSON object.
    BadHeader(String),
    /// The header contradicts the file (version, encoding, compression,
    /// payload or thumbnail).
    HeaderMismatch(&'static str),
    /// Bytes after the digest.
    TrailingBytes(u64),
    /// The file digest does not match.
    FileDigest,
    /// The payload digest does not match.
    PayloadDigest,
    /// (ADR-0060) The stored payload does not decompress to `payload_bytes`.
    Decompress(String),
}

impl NativeError {
    /// A short stable code.
    #[must_use]
    pub fn code(&self) -> String {
        match self {
            Self::Io(_) => "io".into(),
            Self::TooLarge { part, .. } => format!("too-large:{part}"),
            Self::Truncated { part } => format!("truncated:{part}"),
            Self::BadMagic => "bad-magic".into(),
            Self::PreRelease { found } => format!("pre-release:{found}"),
            Self::UnsupportedVersion { found, .. } => format!("unsupported-version:{found}"),
            Self::BadHeader(_) => "bad-header".into(),
            Self::HeaderMismatch(what) => format!("header-mismatch:{what}"),
            Self::TrailingBytes(_) => "trailing-bytes".into(),
            Self::FileDigest => "file-digest".into(),
            Self::PayloadDigest => "payload-digest".into(),
            Self::Decompress(_) => "decompress".into(),
        }
    }
}

impl fmt::Display for NativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m) => write!(f, "{m}"),
            Self::TooLarge { part, bytes, limit } => {
                write!(
                    f,
                    "the {part} is {bytes} bytes, more than the {limit} allowed"
                )
            }
            Self::Truncated { part } => write!(f, "the file ends inside the {part}"),
            Self::BadMagic => write!(f, "not a Cotoroid save (bad magic)"),
            Self::PreRelease { found } => write!(
                f,
                "a Cotoroid save of format {found}, made by a build from before the public \
                 release; this build reads format {FORMAT_VERSION} and cannot read it"
            ),
            Self::UnsupportedVersion { found, supported } => write!(
                f,
                "a Cotoroid save of format version {found}, made by a newer build; this build \
                 reads version {supported}"
            ),
            Self::BadHeader(m) => write!(f, "the header is not valid: {m}"),
            Self::HeaderMismatch(what) => write!(f, "the header's {what} contradicts the file"),
            Self::TrailingBytes(n) => write!(f, "{n} bytes after the digest"),
            Self::FileDigest => write!(f, "the file digest does not match (damaged or edited)"),
            Self::PayloadDigest => write!(f, "the payload digest does not match"),
            Self::Decompress(m) => write!(f, "the payload does not decompress: {m}"),
        }
    }
}

impl std::error::Error for NativeError {}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    to_hex(&sha256(bytes))
}

/// The format version check of the prefix.
const fn check_version(version: u32) -> Result<(), NativeError> {
    if version < FORMAT_VERSION {
        return Err(NativeError::PreRelease { found: version });
    }
    if version > FORMAT_VERSION {
        return Err(NativeError::UnsupportedVersion {
            found: version,
            supported: FORMAT_VERSION,
        });
    }
    Ok(())
}

/// The checks of a header against what the layout says, before the payload
/// is decompressed.
fn check_header(
    header: &NativeHeader,
    version: u32,
    thumbnail_len: u64,
) -> Result<(), NativeError> {
    if header.format_version != version {
        return Err(NativeError::HeaderMismatch("format_version"));
    }
    if header.payload_encoding != PAYLOAD_ENCODING {
        return Err(NativeError::HeaderMismatch("payload_encoding"));
    }
    if header.payload_compression != PAYLOAD_COMPRESSION {
        return Err(NativeError::HeaderMismatch("payload_compression"));
    }
    if header.payload_bytes > MAX_PAYLOAD_BYTES as u64 {
        return Err(NativeError::TooLarge {
            part: "payload",
            bytes: header.payload_bytes,
            limit: MAX_PAYLOAD_BYTES as u64,
        });
    }
    match &header.thumbnail {
        None if thumbnail_len != 0 => Err(NativeError::HeaderMismatch("thumbnail")),
        None => Ok(()),
        Some(t) => {
            if t.bytes != thumbnail_len
                || thumbnail_len == 0
                || t.format != THUMBNAIL_FORMAT
                || t.width == 0
                || t.height == 0
                || t.width > MAX_THUMBNAIL_SIDE
                || t.height > MAX_THUMBNAIL_SIDE
            {
                return Err(NativeError::HeaderMismatch("thumbnail"));
            }
            Ok(())
        }
    }
}

impl NativeSave {
    /// A save of `payload` with `header` and no thumbnail; the header's
    /// format, encoding, compression, payload length and payload digest are
    /// filled in.
    #[must_use]
    pub fn new(mut header: NativeHeader, payload: Vec<u8>) -> Self {
        header.format_version = FORMAT_VERSION;
        PAYLOAD_ENCODING.clone_into(&mut header.payload_encoding);
        PAYLOAD_COMPRESSION.clone_into(&mut header.payload_compression);
        header.payload_bytes = payload.len() as u64;
        header.payload_sha256 = sha256_hex(&payload);
        header.thumbnail = None;
        Self {
            header,
            payload,
            thumbnail: None,
            file_sha256: String::new(),
        }
    }

    /// Puts a thumbnail in the save: `png`, a PNG image of `width` by
    /// `height` pixels. `None` takes it out.
    ///
    /// # Errors
    ///
    /// [`NativeError::TooLarge`] for an image over [`MAX_THUMBNAIL_BYTES`];
    /// [`NativeError::HeaderMismatch`] for bytes that are not a PNG or a
    /// side of 0 or over [`MAX_THUMBNAIL_SIDE`].
    pub fn set_thumbnail(&mut self, png: Option<(Vec<u8>, u32, u32)>) -> Result<(), NativeError> {
        let Some((bytes, width, height)) = png else {
            self.header.thumbnail = None;
            self.thumbnail = None;
            return Ok(());
        };
        if bytes.len() > MAX_THUMBNAIL_BYTES {
            return Err(NativeError::TooLarge {
                part: "thumbnail",
                bytes: bytes.len() as u64,
                limit: MAX_THUMBNAIL_BYTES as u64,
            });
        }
        if !bytes.starts_with(&PNG_SIGNATURE)
            || width == 0
            || height == 0
            || width > MAX_THUMBNAIL_SIDE
            || height > MAX_THUMBNAIL_SIDE
        {
            return Err(NativeError::HeaderMismatch("thumbnail"));
        }
        self.header.thumbnail = Some(Thumbnail {
            format: THUMBNAIL_FORMAT.to_owned(),
            width,
            height,
            bytes: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
        });
        self.thumbnail = Some(bytes);
        Ok(())
    }

    /// The file's bytes (and fills in [`Self::file_sha256`]).
    ///
    /// # Errors
    ///
    /// [`NativeError::TooLarge`] when the header, payload or thumbnail is
    /// over its limit, [`NativeError::BadHeader`] when the header does not
    /// encode.
    pub fn to_bytes(&mut self) -> Result<Vec<u8>, NativeError> {
        self.header.format_version = FORMAT_VERSION;
        PAYLOAD_COMPRESSION.clone_into(&mut self.header.payload_compression);
        let header =
            serde_json::to_vec(&self.header).map_err(|e| NativeError::BadHeader(e.to_string()))?;
        if header.len() > MAX_HEADER_BYTES {
            return Err(NativeError::TooLarge {
                part: "header",
                bytes: header.len() as u64,
                limit: MAX_HEADER_BYTES as u64,
            });
        }
        if self.payload.len() > MAX_PAYLOAD_BYTES {
            return Err(NativeError::TooLarge {
                part: "payload",
                bytes: self.payload.len() as u64,
                limit: MAX_PAYLOAD_BYTES as u64,
            });
        }
        let thumbnail = self.thumbnail.as_deref().unwrap_or_default();
        let thumbnail_len = u32::try_from(thumbnail.len())
            .ok()
            .filter(|n| *n as usize <= MAX_THUMBNAIL_BYTES)
            .ok_or(NativeError::TooLarge {
                part: "thumbnail",
                bytes: thumbnail.len() as u64,
                limit: MAX_THUMBNAIL_BYTES as u64,
            })?;
        let header_len = u32::try_from(header.len()).map_err(|_| NativeError::TooLarge {
            part: "header",
            bytes: header.len() as u64,
            limit: MAX_HEADER_BYTES as u64,
        })?;
        let stored = compress(&self.payload)?;
        let mut out =
            Vec::with_capacity(24 + header.len() + 8 + stored.len() + 4 + thumbnail.len() + 32);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&header_len.to_le_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(&(stored.len() as u64).to_le_bytes());
        out.extend_from_slice(&stored);
        out.extend_from_slice(&thumbnail_len.to_le_bytes());
        out.extend_from_slice(thumbnail);
        let digest = sha256(&out);
        out.extend_from_slice(&digest);
        self.file_sha256 = to_hex(&digest);
        Ok(out)
    }

    /// Reads a file's bytes: the layout, the digests and the header's
    /// agreement with the file. The payload is not decoded.
    ///
    /// # Errors
    ///
    /// [`NativeError`].
    pub fn parse(bytes: &[u8]) -> Result<Self, NativeError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(NativeError::TooLarge {
                part: "file",
                bytes: bytes.len() as u64,
                limit: MAX_FILE_BYTES as u64,
            });
        }
        let mut cur = Cursor { bytes, at: 0 };
        let magic = cur.take(16, "magic")?;
        if magic != MAGIC {
            return Err(NativeError::BadMagic);
        }
        let version = u32::from_le_bytes(array4(cur.take(4, "version")?));
        check_version(version)?;
        let header_len = u32::from_le_bytes(array4(cur.take(4, "header length")?)) as usize;
        if header_len > MAX_HEADER_BYTES {
            return Err(NativeError::TooLarge {
                part: "header",
                bytes: header_len as u64,
                limit: MAX_HEADER_BYTES as u64,
            });
        }
        let header_bytes = cur.take(header_len, "header")?;
        let payload_len = u64::from_le_bytes(array8(cur.take(8, "payload length")?));
        if payload_len > MAX_PAYLOAD_BYTES as u64 {
            return Err(NativeError::TooLarge {
                part: "payload",
                bytes: payload_len,
                limit: MAX_PAYLOAD_BYTES as u64,
            });
        }
        let stored = cur.take(payload_len as usize, "payload")?;
        let thumbnail_len = u32::from_le_bytes(array4(cur.take(4, "thumbnail length")?)) as usize;
        if thumbnail_len > MAX_THUMBNAIL_BYTES {
            return Err(NativeError::TooLarge {
                part: "thumbnail",
                bytes: thumbnail_len as u64,
                limit: MAX_THUMBNAIL_BYTES as u64,
            });
        }
        let thumbnail = cur.take(thumbnail_len, "thumbnail")?;
        let digested = cur.at;
        let digest = cur.take(32, "digest")?;
        if cur.at != bytes.len() {
            return Err(NativeError::TrailingBytes((bytes.len() - cur.at) as u64));
        }
        let body = bytes
            .get(..digested)
            .ok_or(NativeError::Truncated { part: "digest" })?;
        if sha256(body) != digest {
            return Err(NativeError::FileDigest);
        }
        let header: NativeHeader = serde_json::from_slice(header_bytes)
            .map_err(|e| NativeError::BadHeader(e.to_string()))?;
        check_header(&header, version, thumbnail_len as u64)?;
        if let Some(t) = &header.thumbnail
            && (t.sha256 != sha256_hex(thumbnail) || !thumbnail.starts_with(&PNG_SIGNATURE))
        {
            return Err(NativeError::HeaderMismatch("thumbnail"));
        }
        let payload = decompress(stored, header.payload_bytes as usize)?;
        if header.payload_sha256 != sha256_hex(&payload) {
            return Err(NativeError::PayloadDigest);
        }
        Ok(Self {
            header,
            payload,
            thumbnail: (thumbnail_len > 0).then(|| thumbnail.to_vec()),
            file_sha256: to_hex(digest),
        })
    }

    /// Reads and parses a file, refusing one larger than [`MAX_FILE_BYTES`]
    /// before reading it (and reading no more than that).
    ///
    /// # Errors
    ///
    /// [`NativeError`].
    pub fn read(path: &Path) -> Result<Self, NativeError> {
        let meta = std::fs::metadata(path)
            .map_err(|e| NativeError::Io(format!("cannot stat the save: {}", e.kind())))?;
        if !meta.is_file() {
            return Err(NativeError::Io("the save is not a regular file".into()));
        }
        if meta.len() > MAX_FILE_BYTES as u64 {
            return Err(NativeError::TooLarge {
                part: "file",
                bytes: meta.len(),
                limit: MAX_FILE_BYTES as u64,
            });
        }
        let file = std::fs::File::open(path)
            .map_err(|e| NativeError::Io(format!("cannot open the save: {}", e.kind())))?;
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| NativeError::Io(format!("cannot read the save: {}", e.kind())))?;
        Self::parse(&bytes)
    }

    /// Writes the file to `path` through a temporary file next to it, so a
    /// failed write never leaves a half-written save under the name. The
    /// temporary file's name is this writer's own (the process and a
    /// counter), so neither a stale one left by a crash nor another writer
    /// stops the save; the folder is synced after the rename where the
    /// platform allows it. Returns the bytes written.
    ///
    /// # Errors
    ///
    /// [`NativeError`].
    pub fn write(&mut self, path: &Path) -> Result<u64, NativeError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let bytes = self.to_bytes()?;
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
        if let Some(dir) = dir {
            std::fs::create_dir_all(dir).map_err(|e| {
                NativeError::Io(format!("cannot create the save directory: {}", e.kind()))
            })?;
        }
        // Exclusive creation: never follows or truncates a file of that name.
        // A name taken (a crash of a process that had this id) moves on to
        // the next.
        let mut attempt = 0;
        let (tmp, mut file) = loop {
            let mut tmp = path.as_os_str().to_owned();
            tmp.push(format!(
                ".{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let tmp = std::path::PathBuf::from(tmp);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
            {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 64 => {
                    attempt += 1;
                }
                Err(e) => {
                    return Err(NativeError::Io(format!(
                        "cannot create the temporary save: {}",
                        e.kind()
                    )));
                }
            }
        };
        if let Err(e) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return Err(NativeError::Io(format!(
                "cannot write the save: {}",
                e.kind()
            )));
        }
        drop(file);
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            NativeError::Io(format!("cannot move the save into place: {}", e.kind()))
        })?;
        sync_dir(dir.unwrap_or_else(|| Path::new(".")));
        Ok(bytes.len() as u64)
    }
}

/// Makes a rename in `dir` durable. Windows has no folder handle to sync
/// (its rename is durable once the file was synced), so there it does
/// nothing; elsewhere a failure is ignored: the save is in place either way.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// The payload as stored: one zstd frame, level [`ZSTD_LEVEL`],
/// long-distance matching in a 2^[`ZSTD_WINDOW_LOG`] window, one thread
/// (ADR-0060 decision 1).
fn compress(payload: &[u8]) -> Result<Vec<u8>, NativeError> {
    use zstd::zstd_safe::CParameter;
    let fail = |e: std::io::Error| NativeError::Io(format!("cannot compress the payload: {e}"));
    let mut c = zstd::bulk::Compressor::new(ZSTD_LEVEL).map_err(fail)?;
    c.set_parameter(CParameter::EnableLongDistanceMatching(true))
        .map_err(fail)?;
    c.set_parameter(CParameter::WindowLog(ZSTD_WINDOW_LOG))
        .map_err(fail)?;
    c.set_parameter(CParameter::ChecksumFlag(false))
        .map_err(fail)?;
    c.compress(payload).map_err(fail)
}

/// The stored payload decompressed, refused unless it is exactly `expected`
/// bytes: the decompressor has no more room than that, nor a window larger
/// than 2^[`ZSTD_WINDOW_LOG`] (ADR-0060 decision 4).
fn decompress(stored: &[u8], expected: usize) -> Result<Vec<u8>, NativeError> {
    use zstd::zstd_safe::DParameter;
    let fail = |e: std::io::Error| NativeError::Decompress(e.to_string());
    let mut d = zstd::bulk::Decompressor::new().map_err(fail)?;
    d.set_parameter(DParameter::WindowLogMax(ZSTD_WINDOW_LOG))
        .map_err(fail)?;
    let out = d.decompress(stored, expected).map_err(fail)?;
    if out.len() != expected {
        return Err(NativeError::Decompress(format!(
            "{} bytes where the header says {expected}",
            out.len()
        )));
    }
    Ok(out)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize, part: &'static str) -> Result<&'a [u8], NativeError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|e| *e <= self.bytes.len())
            .ok_or(NativeError::Truncated { part })?;
        let s = self
            .bytes
            .get(self.at..end)
            .ok_or(NativeError::Truncated { part })?;
        self.at = end;
        Ok(s)
    }
}

fn array4(s: &[u8]) -> [u8; 4] {
    let mut a = [0u8; 4];
    for (d, b) in a.iter_mut().zip(s) {
        *d = *b;
    }
    a
}

fn array8(s: &[u8]) -> [u8; 8] {
    let mut a = [0u8; 8];
    for (d, b) in a.iter_mut().zip(s) {
        *d = *b;
    }
    a
}

/// Reads the header of a save and checks the file's layout against its
/// length, without reading the payload or the thumbnail (digests are checked
/// when the save is loaded). Bounded: at most 24 + [`MAX_HEADER_BYTES`] + 12
/// bytes are read. Never panics, whatever the file holds.
///
/// # Errors
/// [`NativeError`] with the usual codes.
pub fn read_header(path: &Path) -> Result<(NativeHeader, u64), NativeError> {
    use std::io::{Seek as _, SeekFrom};
    let io = |part: &'static str, e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            NativeError::Truncated { part }
        } else {
            NativeError::Io(format!("cannot read the save {part}: {}", e.kind()))
        }
    };
    let meta = std::fs::metadata(path)
        .map_err(|e| NativeError::Io(format!("cannot stat the save: {}", e.kind())))?;
    if !meta.is_file() {
        return Err(NativeError::Io("the save is not a regular file".into()));
    }
    let len = meta.len();
    if len > MAX_FILE_BYTES as u64 {
        return Err(NativeError::TooLarge {
            part: "file",
            bytes: len,
            limit: MAX_FILE_BYTES as u64,
        });
    }
    let mut file = std::fs::File::open(path)
        .map_err(|e| NativeError::Io(format!("cannot open the save: {}", e.kind())))?;
    let mut prefix = [0_u8; 24];
    file.read_exact(&mut prefix).map_err(|e| io("prefix", e))?;
    if prefix[..16] != MAGIC {
        return Err(NativeError::BadMagic);
    }
    let version = u32::from_le_bytes([prefix[16], prefix[17], prefix[18], prefix[19]]);
    check_version(version)?;
    let header_len = u32::from_le_bytes([prefix[20], prefix[21], prefix[22], prefix[23]]) as usize;
    if header_len > MAX_HEADER_BYTES {
        return Err(NativeError::TooLarge {
            part: "header",
            bytes: header_len as u64,
            limit: MAX_HEADER_BYTES as u64,
        });
    }
    let mut header_bytes = vec![0_u8; header_len];
    file.read_exact(&mut header_bytes)
        .map_err(|e| io("header", e))?;
    let mut payload_len = [0_u8; 8];
    file.read_exact(&mut payload_len)
        .map_err(|e| io("payload length", e))?;
    let payload_len = u64::from_le_bytes(payload_len);
    if payload_len > MAX_PAYLOAD_BYTES as u64 {
        return Err(NativeError::TooLarge {
            part: "payload",
            bytes: payload_len,
            limit: MAX_PAYLOAD_BYTES as u64,
        });
    }
    let thumbnail_at = 32_u64
        .saturating_add(header_len as u64)
        .saturating_add(payload_len);
    if thumbnail_at.saturating_add(4) > len {
        return Err(NativeError::Truncated { part: "payload" });
    }
    file.seek(SeekFrom::Start(thumbnail_at))
        .map_err(|e| io("thumbnail length", e))?;
    let mut thumbnail_len = [0_u8; 4];
    file.read_exact(&mut thumbnail_len)
        .map_err(|e| io("thumbnail length", e))?;
    let thumbnail_len = u64::from(u32::from_le_bytes(thumbnail_len));
    if thumbnail_len > MAX_THUMBNAIL_BYTES as u64 {
        return Err(NativeError::TooLarge {
            part: "thumbnail",
            bytes: thumbnail_len,
            limit: MAX_THUMBNAIL_BYTES as u64,
        });
    }
    // 24 + H + 8 + P + 4 + T + 32 is the file: a short file is truncated, a
    // long one has bytes after the digest.
    let expected = thumbnail_at
        .saturating_add(4)
        .saturating_add(thumbnail_len)
        .saturating_add(32);
    if expected > len {
        return Err(NativeError::Truncated { part: "digest" });
    }
    if expected < len {
        return Err(NativeError::TrailingBytes(len - expected));
    }
    let header: NativeHeader =
        serde_json::from_slice(&header_bytes).map_err(|e| NativeError::BadHeader(e.to_string()))?;
    check_header(&header, version, thumbnail_len)?;
    Ok((header, len))
}

/// A save's thumbnail, read without the payload: the PNG bytes, or `None`
/// when the save has none. The thumbnail's digest is checked; the file's is
/// not (that needs the whole file).
///
/// # Errors
/// [`NativeError`] with the usual codes.
pub fn read_thumbnail(path: &Path) -> Result<Option<Vec<u8>>, NativeError> {
    use std::io::{Seek as _, SeekFrom};
    let (header, len) = read_header(path)?;
    let Some(t) = header.thumbnail else {
        return Ok(None);
    };
    let mut file = std::fs::File::open(path)
        .map_err(|e| NativeError::Io(format!("cannot open the save: {}", e.kind())))?;
    let at = len.saturating_sub(32).saturating_sub(t.bytes);
    file.seek(SeekFrom::Start(at))
        .map_err(|e| NativeError::Io(format!("cannot read the thumbnail: {}", e.kind())))?;
    let mut bytes = vec![0_u8; usize::try_from(t.bytes).unwrap_or(0)];
    file.read_exact(&mut bytes)
        .map_err(|e| NativeError::Io(format!("cannot read the thumbnail: {}", e.kind())))?;
    if sha256_hex(&bytes) != t.sha256 || !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(NativeError::HeaderMismatch("thumbnail"));
    }
    Ok(Some(bytes))
}

/// A header for tests.
#[cfg(test)]
pub(crate) fn test_header() -> NativeHeader {
    NativeHeader {
        format_version: 0,
        payload_encoding: String::new(),
        payload_compression: String::new(),
        schema_version: 1,
        protocol_version: 10,
        writer: "test".into(),
        game: GameId::K1,
        profile: "synthetic".into(),
        mod_set: None,
        content_fingerprint: "00".repeat(32),
        module: "m".into(),
        area: "a".into(),
        tick: 42,
        origin: RunOrigin::tool("test"),
        kept_modules: vec![],
        snapshot_hash: "11".repeat(32),
        payload_bytes: 0,
        payload_sha256: String::new(),
        character: None,
        parent: None,
        saved_at: None,
        play_seconds: None,
        thumbnail: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn header() -> NativeHeader {
        test_header()
    }

    /// A small valid PNG signature followed by bytes: enough for the
    /// container, which does not decode the image.
    fn png(n: usize) -> Vec<u8> {
        let mut v = PNG_SIGNATURE.to_vec();
        v.extend((0..n).map(|i| (i % 251) as u8));
        v
    }

    /// A format 2 file, as builds before the public release wrote it: no
    /// thumbnail length, an older header.
    fn format_2_file(payload: &[u8]) -> Vec<u8> {
        let json = br#"{"format_version":2,"payload_encoding":"csb1","protocol_version":51}"#;
        let stored = compress(payload).expect("compresses");
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&2_u32.to_le_bytes());
        out.extend_from_slice(&u32::try_from(json.len()).expect("len").to_le_bytes());
        out.extend_from_slice(json);
        out.extend_from_slice(&(stored.len() as u64).to_le_bytes());
        out.extend_from_slice(&stored);
        let digest = sha256(&out);
        out.extend_from_slice(&digest);
        out
    }

    #[test]
    fn a_save_from_before_the_public_release_is_refused_with_its_own_code() {
        let bytes = format_2_file(&[1, 2, 3]);
        let err = NativeSave::parse(&bytes).expect_err("format 2 is refused");
        assert_eq!(err.code(), "pre-release:2");
        assert!(
            err.to_string().contains("before the public release"),
            "{err}"
        );
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("old.cotsav");
        std::fs::write(&path, &bytes).expect("writes");
        assert_eq!(
            read_header(&path).expect_err("refused").code(),
            "pre-release:2"
        );
        let mut one = bytes.clone();
        one[16] = 1;
        assert_eq!(
            NativeSave::parse(&one).expect_err("refused").code(),
            "pre-release:1"
        );
    }

    #[test]
    fn a_frame_that_decompresses_to_more_than_the_header_says_is_refused_adr0060() {
        // A bomb: a small frame of a large payload under a header that
        // claims little.
        let mut save = NativeSave::new(header(), vec![0; 1 << 20]);
        save.header.payload_bytes = 16;
        let bytes = save.to_bytes().expect("writes");
        assert!(bytes.len() < 4096);
        assert_eq!(
            NativeSave::parse(&bytes).expect_err("refused").code(),
            "decompress"
        );
        // A header over the limit is refused before anything is allocated.
        let mut save = NativeSave::new(header(), vec![0; 8]);
        save.header.payload_bytes = MAX_PAYLOAD_BYTES as u64 + 1;
        let bytes = save.to_bytes().expect("writes");
        assert_eq!(
            NativeSave::parse(&bytes).expect_err("refused").code(),
            "too-large:payload"
        );
    }

    #[test]
    fn a_damaged_frame_with_a_matching_file_digest_is_refused_adr0060() {
        let payload: Vec<u8> = (0..20_000_u32).map(|i| (i * 31 % 251) as u8).collect();
        let mut save = NativeSave::new(header(), payload);
        let bytes = save.to_bytes().expect("writes");
        // Damage the frame, then put a digest over the damage.
        let mut bad = bytes[..bytes.len() - 32].to_vec();
        let mid = bad.len() - 40;
        bad[mid] ^= 0xff;
        let digest = sha256(&bad);
        bad.extend_from_slice(&digest);
        let code = NativeSave::parse(&bad).expect_err("refused").code();
        assert!(code == "decompress" || code == "payload-digest", "{code}");
    }

    fn file() -> Vec<u8> {
        NativeSave::new(header(), vec![1, 2, 3, 4, 5])
            .to_bytes()
            .expect("writes")
    }

    #[test]
    fn a_save_round_trips_and_the_bytes_are_deterministic() {
        let bytes = file();
        assert_eq!(bytes, file());
        let save = NativeSave::parse(&bytes).expect("parses");
        assert_eq!(save.payload, vec![1, 2, 3, 4, 5]);
        assert_eq!(save.thumbnail, None);
        assert_eq!(save.header.tick, 42);
        assert_eq!(save.header.format_version, FORMAT_VERSION);
        assert_eq!(save.header.payload_compression, PAYLOAD_COMPRESSION);
        assert_eq!(save.header.payload_bytes, 5);
        assert_eq!(&bytes[..16], &MAGIC);
    }

    #[test]
    fn refusals_have_codes() {
        let bytes = file();
        let code = |b: &[u8]| NativeSave::parse(b).expect_err("refused").code();
        assert_eq!(code(&bytes[..10]), "truncated:magic");
        let mut magic = bytes.clone();
        magic[0] = b'X';
        assert_eq!(code(&magic), "bad-magic");
        let mut version = bytes.clone();
        version[16] = 4;
        assert_eq!(code(&version), "unsupported-version:4");
        let mut flipped = bytes.clone();
        flipped[30] ^= 1;
        assert_eq!(code(&flipped), "file-digest");
        let mut long = bytes.clone();
        long.push(0);
        assert_eq!(code(&long), "trailing-bytes");
        assert_eq!(code(&bytes[..bytes.len() - 1]), "truncated:digest");
        let mut huge = bytes.clone();
        huge[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(code(&huge), "too-large:header");
    }

    #[test]
    fn a_header_that_contradicts_the_file_is_refused() {
        let mut save = NativeSave::new(header(), vec![9; 3]);
        save.header.payload_bytes = 4;
        let bytes = save.to_bytes().expect("writes");
        assert_eq!(
            NativeSave::parse(&bytes).expect_err("refused").code(),
            "decompress",
            "the frame holds fewer bytes than the header says"
        );
        let mut save = NativeSave::new(header(), vec![9; 3]);
        save.header.payload_sha256 = "00".into();
        let bytes = save.to_bytes().expect("writes");
        assert_eq!(
            NativeSave::parse(&bytes).expect_err("refused").code(),
            "payload-digest"
        );
    }

    /// The header is JSON a reader outside Cotoroid can use: every required
    /// field is there, and a field this build does not know is ignored.
    #[test]
    fn the_header_is_plain_json_with_its_required_fields() {
        let mut h = header();
        h.character = Some(SavedCharacter {
            name: "Ana Vel".into(),
            classes: vec![SavedClass { class: 1, level: 3 }],
        });
        h.origin = RunOrigin::content(Some(r#"{"name":{"first":"Ana","last":"Vel"}}"#));
        h.saved_at = Some(rfc3339_utc(1_797_516_189));
        h.play_seconds = Some(3600);
        let mut save = NativeSave::new(h, vec![1]);
        let bytes = save.to_bytes().expect("writes");
        let len = u32::from_le_bytes(array4(&bytes[20..24])) as usize;
        let json: serde_json::Value = serde_json::from_slice(&bytes[24..24 + len]).expect("json");
        for key in [
            "format_version",
            "payload_encoding",
            "payload_compression",
            "schema_version",
            "protocol_version",
            "writer",
            "game",
            "profile",
            "content_fingerprint",
            "module",
            "area",
            "tick",
            "origin",
            "kept_modules",
            "snapshot_hash",
            "payload_bytes",
            "payload_sha256",
        ] {
            assert!(json.get(key).is_some(), "{key}");
        }
        assert_eq!(json["game"], "k1");
        assert_eq!(json["payload_compression"], "zstd");
        assert_eq!(json["origin"]["kind"], "content");
        assert_eq!(json["character"]["classes"][0]["level"], 3);
        assert_eq!(json["saved_at"], "2026-12-17T14:03:09Z");
        // A header without a required field is refused; an unknown one is
        // ignored.
        let mut missing = json.clone();
        missing
            .as_object_mut()
            .expect("object")
            .remove("payload_compression");
        assert!(serde_json::from_value::<NativeHeader>(missing).is_err());
        let mut extra = json;
        extra["from_a_later_build"] = serde_json::json!(1);
        assert!(serde_json::from_value::<NativeHeader>(extra).is_ok());
    }

    #[test]
    fn the_origin_says_how_the_run_began_and_how_often_it_went_on() {
        let o = RunOrigin::content(Some(r#"{"name":{"first":"Ana","last":"Vel"}}"#));
        assert_eq!(o.player_name().as_deref(), Some("Ana Vel"));
        assert!(
            o.header_line()
                .starts_with("run header: start content; run header: player spec {")
        );
        let on = o.continued().continued();
        assert_eq!(on.continued, 2);
        assert!(on.header_line().ends_with(" | continued 2"));
        assert_eq!(
            RunOrigin::content(None).header_line(),
            "run header: start content"
        );
        assert_eq!(RunOrigin::content(Some("not json")).player_name(), None);
        assert_eq!(
            RunOrigin::original_save("ab", "m").header_line(),
            "run header: start save sha256:ab module m"
        );
        let json = serde_json::to_value(RunOrigin::tool("t")).expect("json");
        assert_eq!(json, serde_json::json!({"kind": "tool", "name": "t"}));
    }

    #[test]
    fn the_save_date_is_rfc3339_utc() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339_utc(1_797_516_189), "2026-12-17T14:03:09Z");
    }

    #[test]
    fn a_thumbnail_round_trips_and_is_bounded_and_digested() {
        let mut save = NativeSave::new(header(), vec![1, 2, 3]);
        save.set_thumbnail(Some((png(500), 320, 180)))
            .expect("thumbnail");
        let bytes = save.to_bytes().expect("writes");
        let back = NativeSave::parse(&bytes).expect("parses");
        assert_eq!(back.thumbnail.as_deref(), Some(png(500).as_slice()));
        let t = back.header.thumbnail.as_ref().expect("in the header");
        assert_eq!((t.width, t.height, t.bytes), (320, 180, 508));
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("t.cotsav");
        std::fs::write(&path, &bytes).expect("writes");
        assert_eq!(read_header(&path).expect("header").0, back.header);
        assert_eq!(read_thumbnail(&path).expect("reads"), Some(png(500)));
        // Not a PNG, too large or too wide: refused before it is written.
        assert!(save.set_thumbnail(Some((vec![1, 2, 3], 1, 1))).is_err());
        assert!(
            save.set_thumbnail(Some((png(MAX_THUMBNAIL_BYTES), 1, 1)))
                .is_err()
        );
        assert!(save.set_thumbnail(Some((png(4), 2000, 1))).is_err());
        // A thumbnail the header does not describe is refused.
        let mut lying = NativeSave::new(header(), vec![1]);
        lying.thumbnail = Some(png(8));
        let bytes = lying.to_bytes().expect("writes");
        assert_eq!(
            NativeSave::parse(&bytes).expect_err("refused").code(),
            "header-mismatch:thumbnail"
        );
        // Taken out again: the file has none.
        save.set_thumbnail(None).expect("none");
        let bytes = save.to_bytes().expect("writes");
        assert_eq!(NativeSave::parse(&bytes).expect("parses").thumbnail, None);
    }

    #[test]
    fn write_and_read_through_a_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sub").join("quick.cotsav");
        let mut save = NativeSave::new(header(), vec![7; 100]);
        let written = save.write(&path).expect("writes");
        let back = NativeSave::read(&path).expect("reads");
        assert_eq!(back.payload, vec![7; 100]);
        assert_eq!(written, std::fs::metadata(&path).expect("meta").len());
        assert_eq!(back.file_sha256, save.file_sha256);
        assert!(NativeSave::read(dir.path()).is_err());
        // Quicksave replaces an existing file on all supported platforms.
        save.payload = vec![8; 50];
        save.header.payload_bytes = save.payload.len() as u64;
        save.header.payload_sha256 = sha256_hex(&save.payload);
        save.write(&path).expect("replaces");
        assert_eq!(
            NativeSave::read(&path).expect("replacement").payload,
            vec![8; 50]
        );
        // No temporary file is left behind.
        let left: Vec<_> = std::fs::read_dir(path.parent().expect("dir"))
            .expect("lists")
            .map(|e| e.expect("entry").file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("quick.cotsav")]);
    }

    /// A temporary file a crash left behind (under the old fixed name, or
    /// one like this build's) never blocks the slot, and is left alone.
    #[test]
    fn a_stale_temporary_file_does_not_block_the_save() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("quick.cotsav");
        let stale = [
            dir.path().join("quick.cotsav.tmp"),
            dir.path()
                .join(format!("quick.cotsav.{}-0.tmp", std::process::id())),
        ];
        for s in &stale {
            std::fs::write(s, b"left by a crash").expect("stale file");
        }
        let mut save = NativeSave::new(header(), vec![7; 100]);
        save.write(&path).expect("saves despite the stale files");
        save.write(&path).expect("and again");
        assert_eq!(
            NativeSave::read(&path).expect("reads").payload,
            vec![7; 100]
        );
        for s in &stale {
            assert_eq!(std::fs::read(s).expect("left alone"), b"left by a crash");
        }
    }

    proptest! {
        #[test]
        fn mutated_files_never_panic(flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..6)) {
            let mut bytes = file();
            for (at, v) in flips {
                let i = at % bytes.len();
                bytes[i] = v;
            }
            let _ = NativeSave::parse(&bytes);
        }

        #[test]
        fn arbitrary_files_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = NativeSave::parse(&bytes);
        }
    }
}
