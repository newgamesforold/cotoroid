// SPDX-License-Identifier: GPL-3.0-or-later

//! WAV headers, as KotOR ships them. **Header only: no audio is decoded.**
//!
//! KotOR stores voice-over and effects as RIFF/WAVE files, but two kinds of
//! file are not plain WAVE (the reference engines all special-case them):
//!
//! * **Fake leading frame** ([`Wrapper::FakeFrame470`]): the file starts with
//!   the four bytes `FF F3 60 C4` (an MP3 frame header) and 470 bytes of
//!   filler; the real RIFF/WAVE starts at byte 470.
//! * **MP3 stub** ([`Wrapper::Mp3Stub58`], [`Wrapper::Mp3Stub`]): a RIFF
//!   header whose `fmt ` chunk says something harmless (PCM, 8 bit) and whose
//!   `data` chunk has size 0. The bytes after that header are an MP3 stream.
//!
//! [`WavInfo::parse`] reads whole files and [`WavInfo::parse_prefix`] reads
//! only the first [`HEADER_PREFIX_LEN`] bytes plus the true file length, so a
//! content checker can compute voice-over durations without loading the
//! audio. The byte layouts, the reference-engine differences and the
//! duration rules are in `specs/formats/wav.md`.
//!
//! # Duration
//!
//! [`WavInfo::duration_ms`] is computed with integer arithmetic only, in
//! `u128` intermediates, and rounded to the nearest millisecond with ties
//! rounding up: `ms = floor((2 * n * 1000 + d) / (2 * d))` for `n` units of
//! audio at `d` units per second. It is `None` whenever the header does not
//! give enough to compute one (zero sample rate, zero block size, unknown
//! encoding, no MP3 frame found...).

use std::fmt;

/// The number of leading bytes that is enough to parse every valid file: the
/// 470-byte fake frame, the RIFF chunks before `data` and, for an MP3 payload,
/// the scan for the first frame and its Xing/Info tag. A file shorter than
/// this is parsed whole.
pub const HEADER_PREFIX_LEN: usize = 4096;
/// Length of the fake leading frame ([`Wrapper::FakeFrame470`]).
pub const FAKE_FRAME_LEN: u64 = 470;
/// The first four bytes of a file with a fake leading frame.
pub const FAKE_FRAME_MAGIC: [u8; 4] = [0xFF, 0xF3, 0x60, 0xC4];
/// The eight-byte prefix of a `.bmu` file (`BMU V1.0`): the
/// rest is an MP3 stream.
pub const BMU_MAGIC: [u8; 8] = *b"BMU V1.0";
/// Length of [`BMU_MAGIC`].
pub const BMU_PREFIX_LEN: u64 = 8;
/// Header length of the usual MP3 stub: `RIFF`, `WAVE`, an 18-byte `fmt `, a
/// 4-byte `fact` and an empty `data` chunk header.
pub const MP3_STUB_LEN: u64 = 58;
/// The RIFF size field of the usual MP3 stub (`58 - 8`).
pub const MP3_STUB_RIFF_SIZE: u32 = 50;

/// Most chunks read before the `data` chunk.
const MAX_CHUNKS: usize = 64;
/// Most chunk ids remembered in [`WavInfo::pre_data_chunks`].
const MAX_REMEMBERED_CHUNKS: usize = 32;
/// How many bytes after the start of an MP3 stream are searched for the
/// first frame header.
const MP3_SCAN: u64 = 1024;
/// Bytes of an MP3 frame needed to read the Xing/Info tag counters.
const XING_NEED: u64 = 12;

/// Errors from reading a WAV header.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WavError {
    /// The input is shorter than the smallest thing that could be a header.
    #[error("WAV: input too short ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The first four bytes are neither `RIFF`, the fake-frame magic, nor an
    /// MP3 start.
    #[error("WAV: unrecognised signature {found:02x?}")]
    BadSignature {
        /// The first four bytes.
        found: [u8; 4],
    },
    /// A fake leading frame is not followed by `RIFF` at offset 470.
    #[error("WAV: the fake leading frame is not followed by a RIFF header")]
    FakeFrameWithoutRiff,
    /// The RIFF form type is not `WAVE`.
    #[error("WAV: RIFF form type is {found:02x?}, not WAVE")]
    NotWave {
        /// Bytes 8..12 of the RIFF header.
        found: [u8; 4],
    },
    /// The `data` chunk comes before any `fmt ` chunk.
    #[error("WAV: no fmt chunk before the data chunk")]
    NoFmtChunk,
    /// The `fmt ` chunk is smaller than the 16 bytes every format has.
    #[error("WAV: fmt chunk is {size} bytes; at least 16 are needed")]
    FmtTooShort {
        /// Declared chunk size.
        size: u32,
    },
    /// The file ends (or a chunk overruns it) before a `data` chunk.
    #[error("WAV: no data chunk")]
    NoDataChunk,
    /// More than 64 chunks before the `data` chunk.
    #[error("WAV: more than {MAX_CHUNKS} chunks before the data chunk")]
    TooManyChunks,
    /// The header needs more bytes than the (whole) input has.
    #[error("WAV: header needs {needed} bytes but the file has {len}")]
    Truncated {
        /// Offset one past the last byte needed.
        needed: u64,
        /// File length.
        len: u64,
    },
    /// A prefix was supplied that is too short for this header; read at least
    /// `needed` bytes and parse again.
    #[error("WAV: header needs {needed} bytes but only {have} were supplied")]
    NeedMoreData {
        /// Offset one past the last byte needed.
        needed: u64,
        /// Bytes supplied.
        have: u64,
    },
    /// The prefix is longer than the stated file length.
    #[error("WAV: prefix of {prefix} bytes is longer than the stated file length {total}")]
    PrefixLongerThanFile {
        /// Prefix length.
        prefix: u64,
        /// Stated total length.
        total: u64,
    },
}

/// How the file wraps the real audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Wrapper {
    /// A plain RIFF/WAVE file.
    None,
    /// `FF F3 60 C4` and 470 bytes of filler, then a RIFF/WAVE
    /// ([`FAKE_FRAME_LEN`]). Used by the effects in `streamsounds`.
    FakeFrame470,
    /// A 58-byte RIFF header (RIFF size 50, 18-byte `fmt `, `fact`, empty
    /// `data`) in front of an MP3 stream. Used by the voice-over in
    /// `streamwaves`.
    Mp3Stub58,
    /// A RIFF header with an empty `data` chunk and more bytes after it, but
    /// not the 58-byte shape: the rest is an MP3 stream.
    Mp3Stub,
    /// No RIFF at all: the file starts with an ID3v2 tag or an MP3 frame.
    BareMp3,
    /// The eight-byte `BMU V1.0` prefix of a `.bmu` file ([`BMU_MAGIC`]) in
    /// front of an MP3 stream; `RIFF` files at offset 0 or 470 are the other
    /// wrappers.
    Bmu8,
}

impl Wrapper {
    /// A short kebab-case name for scan notes.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::FakeFrame470 => "fake-frame-470",
            Self::Mp3Stub58 => "mp3-stub-58",
            Self::Mp3Stub => "mp3-stub",
            Self::BareMp3 => "bare-mp3",
            Self::Bmu8 => "bmu-8",
        }
    }
}

/// What the audio bytes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum WavEncoding {
    /// Linear PCM (format tag 1).
    Pcm,
    /// IMA ADPCM (format tags `0x11` and `0x69`).
    ImaAdpcm,
    /// MPEG audio (format tags `0x55` and `0x50`, or an MP3 stub / bare MP3).
    Mp3,
    /// Any other format tag; no duration is computed.
    Other(u16),
}

impl WavEncoding {
    /// The encoding for a format tag.
    #[must_use]
    pub fn from_tag(tag: u16) -> Self {
        match tag {
            0x0001 => Self::Pcm,
            0x0011 | 0x0069 => Self::ImaAdpcm,
            0x0055 | 0x0050 => Self::Mp3,
            other => Self::Other(other),
        }
    }

    /// A short kebab-case name for scan notes (`pcm`, `ima-adpcm`, `mp3`,
    /// `other-0x0003`).
    #[must_use]
    pub fn code(self) -> String {
        match self {
            Self::Pcm => "pcm".to_owned(),
            Self::ImaAdpcm => "ima-adpcm".to_owned(),
            Self::Mp3 => "mp3".to_owned(),
            Self::Other(tag) => format!("other-0x{tag:04x}"),
        }
    }
}

impl fmt::Display for WavEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.code())
    }
}

/// The `fmt ` chunk exactly as declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FmtChunk {
    /// Declared chunk size.
    pub chunk_size: u32,
    /// Format tag.
    pub tag: u16,
    /// For `WAVE_FORMAT_EXTENSIBLE` (`0xFFFE`) with a full extension, the
    /// first two bytes of the sub-format GUID; otherwise equal to `tag`.
    pub effective_tag: u16,
    /// Channels.
    pub channels: u16,
    /// Samples per second.
    pub sample_rate: u32,
    /// Average bytes per second.
    pub avg_bytes_per_sec: u32,
    /// Block alignment in bytes.
    pub block_align: u16,
    /// Bits per sample.
    pub bits_per_sample: u16,
}

/// Something odd about a header. None of these is an error: the typed result
/// still carries everything that could be read. Each kind appears at most
/// once per file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WavAnomaly {
    /// The `data` chunk declares more bytes than the file has after it.
    DeclaredDataExceedsFile {
        /// Declared data length.
        declared: u32,
        /// Bytes actually available after the chunk header.
        available: u64,
    },
    /// The file has more bytes after the declared data (other than one RIFF
    /// pad byte).
    TrailingBytes(u64),
    /// The RIFF size field is not `file length - 8` (relative to the start of
    /// the real RIFF). Not reported for MP3 stubs, which lie by design.
    RiffSizeMismatch {
        /// RIFF size field.
        declared: u32,
        /// Expected value.
        expected: u64,
    },
    /// The `data` chunk is empty and nothing follows it.
    EmptyData,
    /// Sample rate 0.
    ZeroSampleRate,
    /// Channel count 0.
    ZeroChannels,
    /// Bits per sample 0 for PCM.
    ZeroBitsPerSample,
    /// Block alignment 0 where it is needed (IMA ADPCM).
    ZeroBlockAlign,
    /// The block alignment does not equal `channels * bytes per sample`
    /// (PCM).
    BlockAlignMismatch {
        /// Declared block alignment.
        declared: u16,
        /// `channels * ceil(bits / 8)`.
        expected: u32,
    },
    /// The average bytes per second does not equal
    /// `sample rate * block alignment` (PCM).
    AvgBytesMismatch {
        /// Declared value.
        declared: u32,
        /// Computed value.
        expected: u64,
    },
    /// The `fact` sample count is larger than the blocks can hold, so it was
    /// ignored (IMA ADPCM).
    FactExceedsData {
        /// The `fact` value.
        fact: u32,
        /// Samples the data blocks can hold.
        computed: u64,
    },
    /// An MP3 payload with no valid frame header in the first 1024 bytes.
    Mp3NoFrame,
    /// An MP3 payload whose first frame is not at the start of the stream
    /// (other than a leading ID3v2 tag).
    Mp3LeadingJunk(u32),
    /// An MP3 frame with the "free format" bitrate (no CBR duration).
    Mp3FreeFormat,
    /// The Xing/Info tag's frame count does not match the length of the audio
    /// (beyond a few frames of slack), so it was ignored and the duration comes
    /// from the constant-bitrate arithmetic instead.
    Mp3TagFramesMismatch {
        /// Frames the tag claims.
        tag_frames: u32,
    },
}

impl WavAnomaly {
    /// A short kebab-case name for scan notes.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::DeclaredDataExceedsFile { .. } => "data-length-exceeds-file",
            Self::TrailingBytes(_) => "trailing-bytes-after-data",
            Self::RiffSizeMismatch { .. } => "riff-size-mismatch",
            Self::EmptyData => "empty-data",
            Self::ZeroSampleRate => "zero-sample-rate",
            Self::ZeroChannels => "zero-channels",
            Self::ZeroBitsPerSample => "zero-bits-per-sample",
            Self::ZeroBlockAlign => "zero-block-align",
            Self::BlockAlignMismatch { .. } => "block-align-mismatch",
            Self::AvgBytesMismatch { .. } => "avg-bytes-mismatch",
            Self::FactExceedsData { .. } => "fact-exceeds-data",
            Self::Mp3NoFrame => "mp3-no-frame",
            Self::Mp3LeadingJunk(_) => "mp3-leading-junk",
            Self::Mp3FreeFormat => "mp3-free-format",
            Self::Mp3TagFramesMismatch { .. } => "mp3-tag-frames-mismatch",
        }
    }

    /// True for the two anomalies where the declared data length disagrees
    /// with the real size of the file.
    #[must_use]
    pub fn is_data_length_disagreement(&self) -> bool {
        matches!(
            self,
            Self::DeclaredDataExceedsFile { .. } | Self::TrailingBytes(_)
        )
    }
}

/// MPEG audio version of an MP3 frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpegVersion {
    /// MPEG-1 (32, 44.1, 48 kHz).
    V1,
    /// MPEG-2 (16, 22.05, 24 kHz).
    V2,
    /// MPEG-2.5 (8, 11.025, 12 kHz).
    V25,
}

/// What the first MP3 frame (and its Xing/Info tag) says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mp3Info {
    /// MPEG version.
    pub version: MpegVersion,
    /// Bitrate in bits per second; `None` for the free-format index 0.
    pub bitrate_bps: Option<u32>,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// 1 (mono) or 2.
    pub channels: u16,
    /// 576 or 1152.
    pub samples_per_frame: u32,
    /// Absolute offset of the first frame header.
    pub frame_offset: u64,
    /// Length in bytes of the first frame (`None` for free format).
    pub frame_len: Option<u32>,
    /// True if the first frame is a Xing/Info tag frame (no audio).
    pub tag_frame: bool,
    /// The audio frame count from the Xing/Info tag, if it has one.
    pub tag_frames: Option<u32>,
    /// True if the tag is `Xing` (variable bitrate) rather than `Info`
    /// (constant bitrate). A VBR frame count cannot be checked against the
    /// byte length.
    pub tag_vbr: bool,
}

/// Everything the header says about a WAV file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavInfo {
    /// Length of the whole file, as supplied.
    pub total_len: u64,
    /// The wrapper variant.
    pub wrapper: Wrapper,
    /// Offset of the real RIFF header (470 for a fake frame), or of the MP3
    /// stream for a bare MP3; 0 otherwise.
    pub real_offset: u64,
    /// The RIFF size field, if there was a RIFF header.
    pub riff_size: Option<u32>,
    /// The `fmt ` chunk as declared (`None` for a bare MP3). For an MP3 stub
    /// this describes the decoy format, not the audio.
    pub declared: Option<FmtChunk>,
    /// The effective encoding.
    pub encoding: WavEncoding,
    /// Effective channels (from the MP3 frame for MP3 payloads).
    pub channels: u16,
    /// Effective sample rate in Hz (from the MP3 frame for MP3 payloads).
    pub sample_rate: u32,
    /// Bits per sample (0 for MP3 payloads).
    pub bits_per_sample: u16,
    /// Block alignment (0 for MP3 payloads).
    pub block_align: u16,
    /// Average bytes per second (from the bitrate for MP3 payloads, 0 if
    /// unknown).
    pub avg_bytes_per_sec: u32,
    /// Offset of the first audio byte: the `data` chunk body, or the MP3
    /// stream. Also the size of everything in front of the audio.
    pub data_offset: u64,
    /// The `data` chunk size field (`None` for a bare MP3).
    pub declared_data_len: Option<u32>,
    /// Audio bytes in the file: the declared length clamped to what the file
    /// has, or everything after the header for an MP3 payload.
    pub data_len: u64,
    /// The `fact` sample count, if the file has one.
    pub fact_samples: Option<u32>,
    /// MP3 frame facts, when the payload is MP3 and a frame was found.
    pub mp3: Option<Mp3Info>,
    /// Ids of the chunks between `WAVE` and `data` (at most 32).
    pub pre_data_chunks: Vec<[u8; 4]>,
    /// Oddities, each kind at most once.
    pub anomalies: Vec<WavAnomaly>,
    duration_ms: Option<u64>,
}

impl WavInfo {
    /// Parse a whole file.
    ///
    /// # Errors
    ///
    /// A [`WavError`] for a file whose header cannot be read at all.
    pub fn parse(bytes: &[u8]) -> Result<Self, WavError> {
        parse_window(bytes, bytes.len() as u64)
    }

    /// Parse from the first bytes of a file whose true length is `total_len`.
    /// A prefix of [`HEADER_PREFIX_LEN`] bytes (or the whole file if shorter)
    /// is enough for every valid file; the result equals what
    /// [`WavInfo::parse`] gives for the whole file.
    ///
    /// # Errors
    ///
    /// A [`WavError`]; [`WavError::NeedMoreData`] means the header is longer
    /// than the prefix, and carries the length that would suffice.
    pub fn parse_prefix(prefix: &[u8], total_len: u64) -> Result<Self, WavError> {
        let have = prefix.len() as u64;
        if have > total_len {
            return Err(WavError::PrefixLongerThanFile {
                prefix: have,
                total: total_len,
            });
        }
        parse_window(prefix, total_len)
    }

    /// The duration in milliseconds, rounded to nearest with ties up (see the
    /// module documentation); `None` when the header does not determine one.
    #[must_use]
    pub fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }

    /// True if the file has an anomaly with this code.
    #[must_use]
    pub fn has_anomaly(&self, code: &str) -> bool {
        self.anomalies.iter().any(|a| a.code() == code)
    }
}

/// `floor((2 * units * 1000 + per_second) / (2 * per_second))`: milliseconds,
/// rounded to nearest, ties up. `None` if `per_second` is 0 or the result does
/// not fit `u64`.
fn units_to_ms(units: u64, per_second: u64) -> Option<u64> {
    if per_second == 0 {
        return None;
    }
    let n = u128::from(units).checked_mul(2000)?;
    let d = u128::from(per_second);
    u64::try_from(n.checked_add(d)? / d.checked_mul(2)?).ok()
}

fn u16_at(win: &[u8], at: u64) -> Option<u16> {
    let at = usize::try_from(at).ok()?;
    let b = win.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(win: &[u8], at: u64) -> Option<u32> {
    let at = usize::try_from(at).ok()?;
    let b = win.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn id_at(win: &[u8], at: u64) -> Option<[u8; 4]> {
    let at = usize::try_from(at).ok()?;
    win.get(at..at.checked_add(4)?)?.try_into().ok()
}

fn be32_at(win: &[u8], at: u64) -> Option<u32> {
    let at = usize::try_from(at).ok()?;
    let b = win.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn is_chunk_id(id: Option<[u8; 4]>) -> bool {
    id.is_some_and(|id| id.iter().all(|c| (0x20..0x7F).contains(c)))
}

/// The error for a header that needs bytes up to `needed` (exclusive): a real
/// truncation if the window is the whole file, a request for more otherwise.
fn short(win: &[u8], total_len: u64, needed: u64) -> WavError {
    if (win.len() as u64) >= total_len {
        WavError::Truncated {
            needed,
            len: total_len,
        }
    } else {
        WavError::NeedMoreData {
            needed,
            have: win.len() as u64,
        }
    }
}

fn push_once(list: &mut Vec<WavAnomaly>, a: WavAnomaly) {
    if !list.iter().any(|x| x.code() == a.code()) {
        list.push(a);
    }
}

fn parse_window(win: &[u8], total_len: u64) -> Result<WavInfo, WavError> {
    let sig = id_at(win, 0).ok_or(WavError::TooShort { len: total_len })?;
    if win.starts_with(&BMU_MAGIC) {
        return parse_bare_mp3(win, total_len, BMU_PREFIX_LEN, Wrapper::Bmu8);
    }
    if sig == FAKE_FRAME_MAGIC {
        return parse_riff(win, total_len, FAKE_FRAME_LEN, Wrapper::FakeFrame470);
    }
    if &sig == b"RIFF" {
        return parse_riff(win, total_len, 0, Wrapper::None);
    }
    if &sig[..3] == b"ID3" || (sig[0] == 0xFF && sig[1] & 0xE0 == 0xE0) {
        return parse_bare_mp3(win, total_len, 0, Wrapper::BareMp3);
    }
    Err(WavError::BadSignature { found: sig })
}

fn parse_bare_mp3(
    win: &[u8],
    total_len: u64,
    start: u64,
    wrapper: Wrapper,
) -> Result<WavInfo, WavError> {
    let mut anomalies = Vec::new();
    let mp3 = analyse_mp3(win, total_len, start, total_len, &mut anomalies)?;
    let mut info = blank(total_len, wrapper, start);
    info.encoding = WavEncoding::Mp3;
    info.data_offset = start;
    info.data_len = total_len.saturating_sub(start);
    info.anomalies = anomalies;
    apply_mp3(&mut info, mp3);
    let (duration, mismatch) = mp3_duration(&info, total_len);
    info.duration_ms = duration;
    if let Some(tag_frames) = mismatch {
        push_once(
            &mut info.anomalies,
            WavAnomaly::Mp3TagFramesMismatch { tag_frames },
        );
    }
    Ok(info)
}

fn blank(total_len: u64, wrapper: Wrapper, real_offset: u64) -> WavInfo {
    WavInfo {
        total_len,
        wrapper,
        real_offset,
        riff_size: None,
        declared: None,
        encoding: WavEncoding::Other(0),
        channels: 0,
        sample_rate: 0,
        bits_per_sample: 0,
        block_align: 0,
        avg_bytes_per_sec: 0,
        data_offset: 0,
        declared_data_len: None,
        data_len: 0,
        fact_samples: None,
        mp3: None,
        pre_data_chunks: Vec::new(),
        anomalies: Vec::new(),
        duration_ms: None,
    }
}

fn apply_mp3(info: &mut WavInfo, mp3: Option<Mp3Info>) {
    info.mp3 = mp3;
    if let Some(m) = mp3 {
        info.channels = m.channels;
        info.sample_rate = m.sample_rate;
        info.bits_per_sample = 0;
        info.block_align = 0;
        info.avg_bytes_per_sec = m.bitrate_bps.map_or(0, |b| b / 8);
    }
}

fn parse_riff(
    win: &[u8],
    total_len: u64,
    base: u64,
    mut wrapper: Wrapper,
) -> Result<WavInfo, WavError> {
    // The RIFF header: `RIFF`, size, `WAVE`.
    let head_end = base + 12;
    if win.len() < usize::try_from(head_end).unwrap_or(usize::MAX) {
        if total_len < head_end {
            return Err(if base == 0 {
                WavError::TooShort { len: total_len }
            } else {
                WavError::Truncated {
                    needed: head_end,
                    len: total_len,
                }
            });
        }
        return Err(short(win, total_len, head_end));
    }
    if id_at(win, base) != Some(*b"RIFF") {
        return Err(WavError::FakeFrameWithoutRiff);
    }
    let riff_size = u32_at(win, base + 4).ok_or(WavError::TooShort { len: total_len })?;
    let form = id_at(win, base + 8).ok_or(WavError::TooShort { len: total_len })?;
    if &form != b"WAVE" {
        return Err(WavError::NotWave { found: form });
    }

    let mut fmt: Option<FmtChunk> = None;
    let mut fact: Option<u32> = None;
    let mut pre_data: Vec<[u8; 4]> = Vec::new();
    let mut pos = head_end;
    let mut chunks = 0usize;
    let (data_offset, declared_data) = loop {
        if chunks >= MAX_CHUNKS {
            return Err(WavError::TooManyChunks);
        }
        chunks += 1;
        let hdr_end = pos.checked_add(8).ok_or(WavError::NoDataChunk)?;
        if hdr_end > total_len {
            return Err(WavError::NoDataChunk);
        }
        let (Some(id), Some(size)) = (id_at(win, pos), u32_at(win, pos + 4)) else {
            return Err(short(win, total_len, hdr_end));
        };
        let body = hdr_end;
        match &id {
            b"data" => break (body, size),
            b"fmt " => {
                if size < 16 {
                    return Err(WavError::FmtTooShort { size });
                }
                // Read the 16 base bytes, and the 24 more that decide an
                // extensible format, when the chunk has them.
                let want = body + u64::from(size).min(40);
                if want > total_len {
                    return Err(WavError::NoDataChunk);
                }
                if want > win.len() as u64 {
                    return Err(short(win, total_len, want));
                }
                if fmt.is_none() {
                    fmt = read_fmt(win, body, size);
                }
            }
            b"fact" if size >= 4 => {
                let want = body + 4;
                if want > total_len {
                    return Err(WavError::NoDataChunk);
                }
                if want > win.len() as u64 {
                    return Err(short(win, total_len, want));
                }
                if fact.is_none() {
                    fact = u32_at(win, body);
                }
            }
            _ => {}
        }
        if id != *b"fmt " && id != *b"fact" && pre_data.len() < MAX_REMEMBERED_CHUNKS {
            pre_data.push(id);
        }
        // Chunks are word aligned in the RIFF specification, but the
        // reference engines never skip a pad byte. Follow them unless the
        // padded position is the only one that looks like a chunk id.
        let mut next = body.saturating_add(u64::from(size));
        if size & 1 == 1 && !is_chunk_id(id_at(win, next)) && is_chunk_id(id_at(win, next + 1)) {
            next += 1;
        }
        pos = next;
    };

    let fmt = fmt.ok_or(WavError::NoFmtChunk)?;
    let mut info = blank(total_len, wrapper, base);
    info.riff_size = Some(riff_size);
    info.declared = Some(fmt);
    info.encoding = WavEncoding::from_tag(fmt.effective_tag);
    info.channels = fmt.channels;
    info.sample_rate = fmt.sample_rate;
    info.bits_per_sample = fmt.bits_per_sample;
    info.block_align = fmt.block_align;
    info.avg_bytes_per_sec = fmt.avg_bytes_per_sec;
    info.data_offset = data_offset;
    info.declared_data_len = Some(declared_data);
    info.fact_samples = fact;
    info.pre_data_chunks = pre_data;

    let available = total_len.saturating_sub(data_offset);
    let mut anomalies = Vec::new();

    // An empty data chunk with bytes after it is the MP3 stub.
    let stub = declared_data == 0 && available > 0;
    if stub {
        info.encoding = WavEncoding::Mp3;
        info.data_len = available;
        if wrapper == Wrapper::None {
            wrapper = if base == 0 && riff_size == MP3_STUB_RIFF_SIZE && data_offset == MP3_STUB_LEN
            {
                Wrapper::Mp3Stub58
            } else {
                Wrapper::Mp3Stub
            };
            info.wrapper = wrapper;
        }
    } else {
        let declared = u64::from(declared_data);
        if declared > available {
            push_once(
                &mut anomalies,
                WavAnomaly::DeclaredDataExceedsFile {
                    declared: declared_data,
                    available,
                },
            );
            info.data_len = available;
        } else {
            info.data_len = declared;
            let trailing = available - declared;
            // A single byte after an odd-sized chunk is RIFF padding.
            if trailing > u64::from(declared & 1 == 1) {
                push_once(&mut anomalies, WavAnomaly::TrailingBytes(trailing));
            }
        }
        if declared_data == 0 {
            push_once(&mut anomalies, WavAnomaly::EmptyData);
        }
        // The RIFF size should cover everything after its own 8 bytes.
        let expected = total_len.saturating_sub(base).saturating_sub(8);
        if u64::from(riff_size) != expected {
            push_once(
                &mut anomalies,
                WavAnomaly::RiffSizeMismatch {
                    declared: riff_size,
                    expected,
                },
            );
        }
    }

    if info.encoding == WavEncoding::Mp3 {
        let end = data_offset.saturating_add(info.data_len).min(total_len);
        let mp3 = analyse_mp3(win, total_len, data_offset, end, &mut anomalies)?;
        apply_mp3(&mut info, mp3);
        let (duration, mismatch) = mp3_duration(&info, end);
        info.duration_ms = duration;
        if let Some(tag_frames) = mismatch {
            push_once(
                &mut anomalies,
                WavAnomaly::Mp3TagFramesMismatch { tag_frames },
            );
        }
    } else {
        info.duration_ms = sample_duration(&info, &mut anomalies);
    }
    for a in anomalies {
        push_once(&mut info.anomalies, a);
    }
    Ok(info)
}

fn read_fmt(win: &[u8], body: u64, size: u32) -> Option<FmtChunk> {
    let tag = u16_at(win, body)?;
    let mut effective_tag = tag;
    // WAVE_FORMAT_EXTENSIBLE: 16 base bytes, cbSize, valid bits, channel
    // mask, then the 16-byte sub-format GUID whose first two bytes are the
    // real format tag.
    if tag == 0xFFFE && size >= 40 {
        effective_tag = u16_at(win, body + 24)?;
    }
    Some(FmtChunk {
        chunk_size: size,
        tag,
        effective_tag,
        channels: u16_at(win, body + 2)?,
        sample_rate: u32_at(win, body + 4)?,
        avg_bytes_per_sec: u32_at(win, body + 8)?,
        block_align: u16_at(win, body + 12)?,
        bits_per_sample: u16_at(win, body + 14)?,
    })
}

/// Duration for PCM and ADPCM: from sample counts.
fn sample_duration(info: &WavInfo, anomalies: &mut Vec<WavAnomaly>) -> Option<u64> {
    if info.sample_rate == 0 {
        push_once(anomalies, WavAnomaly::ZeroSampleRate);
    }
    if info.channels == 0 {
        push_once(anomalies, WavAnomaly::ZeroChannels);
    }
    match info.encoding {
        WavEncoding::Pcm => {
            if info.bits_per_sample == 0 {
                push_once(anomalies, WavAnomaly::ZeroBitsPerSample);
            }
            let bytes_per_sample = u32::from(info.bits_per_sample).div_ceil(8);
            let expected = u32::from(info.channels) * bytes_per_sample;
            if expected != 0 && u32::from(info.block_align) != expected {
                push_once(
                    anomalies,
                    WavAnomaly::BlockAlignMismatch {
                        declared: info.block_align,
                        expected,
                    },
                );
            }
            let want_avg = u64::from(info.sample_rate) * u64::from(expected);
            if expected != 0 && u64::from(info.avg_bytes_per_sec) != want_avg {
                push_once(
                    anomalies,
                    WavAnomaly::AvgBytesMismatch {
                        declared: info.avg_bytes_per_sec,
                        expected: want_avg,
                    },
                );
            }
            // Decoders use channels and bits; fall back to the block size.
            let frame = if expected != 0 {
                u64::from(expected)
            } else {
                u64::from(info.block_align)
            };
            if frame == 0 {
                return None;
            }
            units_to_ms(info.data_len / frame, u64::from(info.sample_rate))
        }
        WavEncoding::ImaAdpcm => {
            if info.block_align == 0 {
                push_once(anomalies, WavAnomaly::ZeroBlockAlign);
                return None;
            }
            if info.channels == 0 {
                return None;
            }
            let ch = u64::from(info.channels);
            let block = u64::from(info.block_align);
            // Each block starts with a 4-byte header per channel (one
            // sample, a step index) and then 4-bit samples.
            let per_channel = block / ch;
            if per_channel < 4 {
                return None;
            }
            let per_block = (per_channel - 4) * 2 + 1;
            let full = info.data_len / block;
            let rem = (info.data_len % block) / ch;
            let tail = if rem >= 4 { (rem - 4) * 2 + 1 } else { 0 };
            let by_blocks = full.checked_mul(per_block)?.checked_add(tail)?;
            let samples = match info.fact_samples {
                Some(f) if f > 0 && u64::from(f) <= by_blocks => u64::from(f),
                Some(f) if f > 0 => {
                    push_once(
                        anomalies,
                        WavAnomaly::FactExceedsData {
                            fact: f,
                            computed: by_blocks,
                        },
                    );
                    by_blocks
                }
                _ => by_blocks,
            };
            units_to_ms(samples, u64::from(info.sample_rate))
        }
        WavEncoding::Mp3 | WavEncoding::Other(_) => None,
    }
}

/// Duration of an MP3 payload, and the tag frame count if it was rejected.
///
/// With a Xing/Info frame count that agrees with the audio length (within a
/// few frames of slack for padding and a trailing tag), the duration is
/// `frames * samples per frame / sample rate`. Otherwise it is
/// constant-bitrate arithmetic over the bytes from the first audio frame to
/// `end`.
fn mp3_duration(info: &WavInfo, end: u64) -> (Option<u64>, Option<u32>) {
    let Some(m) = info.mp3 else {
        return (None, None);
    };
    let mut start = m.frame_offset;
    if m.tag_frame {
        start = start.saturating_add(u64::from(m.frame_len.unwrap_or(0)));
    }
    let bytes = end.saturating_sub(start);
    let mut rejected = None;
    if let Some(frames) = m.tag_frames {
        let by_tag = u64::from(frames)
            .checked_mul(u64::from(m.samples_per_frame))
            .and_then(|samples| units_to_ms(samples, u64::from(m.sample_rate)));
        if m.tag_vbr {
            // Variable bitrate: the byte length says nothing about the duration.
            return (by_tag, None);
        }
        match (m.bitrate_bps, m.frame_len) {
            (Some(bitrate), Some(frame_len)) => {
                // Bytes the tag implies: frames * samples/frame * bitrate / 8 / rate.
                let implied =
                    u128::from(frames) * u128::from(m.samples_per_frame) * u128::from(bitrate)
                        / (8 * u128::from(m.sample_rate));
                let slack = 3 * u128::from(frame_len) + 256;
                let actual = u128::from(bytes);
                if actual <= implied + slack && implied <= actual + slack {
                    return (by_tag, None);
                }
                rejected = Some(frames);
            }
            // Free format: nothing to check the tag against.
            _ => return (by_tag, None),
        }
    }
    let Some(bitrate) = m.bitrate_bps.map(u64::from) else {
        return (None, rejected);
    };
    // bytes * 8 bits at `bitrate` bits per second.
    let ms = u128::from(bytes)
        .checked_mul(8)
        .and_then(|bits| bits.checked_mul(2000))
        .and_then(|n| n.checked_add(u128::from(bitrate)))
        .and_then(|n| u64::try_from(n / (2 * u128::from(bitrate))).ok());
    (ms, rejected)
}

/// Find the first MP3 frame in `[start, end)` and read its header and Xing /
/// Info tag. `Ok(None)` (with an anomaly) if there is none.
fn analyse_mp3(
    win: &[u8],
    total_len: u64,
    start: u64,
    end: u64,
    anomalies: &mut Vec<WavAnomaly>,
) -> Result<Option<Mp3Info>, WavError> {
    let mut pos = start;
    // An ID3v2 tag: `ID3`, version, flags, 4-byte synchsafe size.
    if id_at(win, pos).is_some_and(|id| &id[..3] == b"ID3") {
        let hdr = pos + 10;
        if hdr > win.len() as u64 {
            if hdr > total_len {
                push_once(anomalies, WavAnomaly::Mp3NoFrame);
                return Ok(None);
            }
            return Err(short(win, total_len, hdr));
        }
        let sz = id_at(win, pos + 6).unwrap_or([0; 4]);
        let size = sz
            .iter()
            .fold(0u64, |acc, b| (acc << 7) | u64::from(b & 0x7F));
        let footer = if win
            .get(usize::try_from(pos + 5).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0)
            & 0x10
            != 0
        {
            10
        } else {
            0
        };
        pos = hdr.saturating_add(size).saturating_add(footer);
    }
    let scan_end = pos.saturating_add(MP3_SCAN).min(end);
    let want = scan_end.saturating_add(4).min(total_len);
    if want > win.len() as u64 {
        return Err(short(win, total_len, want));
    }
    let mut at = pos;
    while at < scan_end {
        if let Some(h) = frame_header(win, at) {
            let mut m = h;
            m.frame_offset = at;
            // Xing / Info tag counters.
            let side = match (m.version, m.channels) {
                (MpegVersion::V1, 1) => 17u64,
                (MpegVersion::V1, _) => 32,
                (_, 1) => 9,
                (_, _) => 17,
            };
            let crc = if win
                .get(usize::try_from(at + 1).unwrap_or(usize::MAX))
                .is_some_and(|b| b & 1 == 0)
            {
                2
            } else {
                0
            };
            let tag_at = at + 4 + crc + side;
            let tag_need = tag_at + XING_NEED;
            if tag_need <= end.min(total_len) {
                if tag_need > win.len() as u64 {
                    return Err(short(win, total_len, tag_need));
                }
                if matches!(id_at(win, tag_at), Some(t) if &t == b"Xing" || &t == b"Info") {
                    m.tag_frame = true;
                    m.tag_vbr = id_at(win, tag_at).is_some_and(|t| &t == b"Xing");
                    let flags = be32_at(win, tag_at + 4).unwrap_or(0);
                    if flags & 1 != 0 {
                        m.tag_frames = be32_at(win, tag_at + 8);
                    }
                }
            }
            if m.bitrate_bps.is_none() {
                push_once(anomalies, WavAnomaly::Mp3FreeFormat);
            }
            if at > start && id_at(win, start).is_some_and(|id| &id[..3] != b"ID3") {
                push_once(
                    anomalies,
                    WavAnomaly::Mp3LeadingJunk(u32::try_from(at - start).unwrap_or(u32::MAX)),
                );
            }
            return Ok(Some(m));
        }
        at += 1;
    }
    push_once(anomalies, WavAnomaly::Mp3NoFrame);
    Ok(None)
}

const BITRATES_V1_L3: [u32; 15] = [
    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const BITRATES_V2_L3: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// Read a Layer III frame header at `at`, or `None` if the bytes are not one.
/// `frame_offset` of the result is left 0 and `tag_*` unset.
fn frame_header(win: &[u8], at: u64) -> Option<Mp3Info> {
    let at = usize::try_from(at).ok()?;
    let h = win.get(at..at.checked_add(4)?)?;
    if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = match (h[1] >> 3) & 3 {
        0 => MpegVersion::V25,
        2 => MpegVersion::V2,
        3 => MpegVersion::V1,
        _ => return None,
    };
    // Layer bits: 01 is Layer III.
    if (h[1] >> 1) & 3 != 1 {
        return None;
    }
    let br_idx = usize::from(h[2] >> 4);
    if br_idx == 15 {
        return None;
    }
    let sr_idx = usize::from((h[2] >> 2) & 3);
    if sr_idx == 3 {
        return None;
    }
    let padding = u32::from((h[2] >> 1) & 1);
    let sample_rate = match (version, sr_idx) {
        (MpegVersion::V1, 0) => 44_100,
        (MpegVersion::V1, 1) => 48_000,
        (MpegVersion::V1, _) => 32_000,
        (MpegVersion::V2, 0) => 22_050,
        (MpegVersion::V2, 1) => 24_000,
        (MpegVersion::V2, _) => 16_000,
        (MpegVersion::V25, 0) => 11_025,
        (MpegVersion::V25, 1) => 12_000,
        (MpegVersion::V25, _) => 8_000,
    };
    let kbps = match version {
        MpegVersion::V1 => BITRATES_V1_L3[br_idx],
        _ => BITRATES_V2_L3[br_idx],
    };
    let channels = if h[3] >> 6 == 3 { 1 } else { 2 };
    let samples_per_frame = if version == MpegVersion::V1 {
        1152
    } else {
        576
    };
    let (bitrate_bps, frame_len) = if kbps == 0 {
        (None, None)
    } else {
        let bps = kbps * 1000;
        let coeff = if version == MpegVersion::V1 { 144 } else { 72 };
        (Some(bps), Some(coeff * bps / sample_rate + padding))
    };
    Some(Mp3Info {
        version,
        bitrate_bps,
        sample_rate,
        channels,
        samples_per_frame,
        frame_offset: 0,
        frame_len,
        tag_frame: false,
        tag_frames: None,
        tag_vbr: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // ---- synthetic byte builders ------------------------------------------

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    fn fmt_body(tag: u16, ch: u16, rate: u32, avg: u32, align: u16, bits: u16) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&tag.to_le_bytes());
        v.extend_from_slice(&ch.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&avg.to_le_bytes());
        v.extend_from_slice(&align.to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v
    }

    /// A RIFF/WAVE with the given chunks; the RIFF size is correct.
    fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = chunks.concat();
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&u32::try_from(body.len() + 4).unwrap().to_le_bytes());
        v.extend_from_slice(b"WAVE");
        v.extend_from_slice(&body);
        v
    }

    fn pcm16(rate: u32, ch: u16, data_len: usize) -> Vec<u8> {
        let align = ch * 2;
        riff(&[
            chunk(
                b"fmt ",
                &fmt_body(1, ch, rate, rate * u32::from(align), align, 16),
            ),
            chunk(b"data", &vec![0u8; data_len]),
        ])
    }

    fn ima(rate: u32, ch: u16, align: u16, blocks: usize, fact: Option<u32>) -> Vec<u8> {
        let mut fmt = fmt_body(0x11, ch, rate, 0, align, 4);
        fmt.extend_from_slice(&2u16.to_le_bytes()); // cbSize
        fmt.extend_from_slice(&0u16.to_le_bytes()); // samples per block (unused)
        let mut chunks = vec![chunk(b"fmt ", &fmt)];
        if let Some(f) = fact {
            chunks.push(chunk(b"fact", &f.to_le_bytes()));
        }
        chunks.push(chunk(b"data", &vec![0u8; blocks * usize::from(align)]));
        riff(&chunks)
    }

    /// An MPEG-1 Layer III mono frame header at 32 kHz, 48 kbit/s (the
    /// shape the voice-over uses): `FF FB 38 C4`.
    const MP3_V1_48K_32: [u8; 4] = [0xFF, 0xFB, 0x38, 0xC4];
    /// MPEG-2 Layer III, 22.05 kHz, 48 kbit/s, mono.
    const MP3_V2_48K_22: [u8; 4] = [0xFF, 0xF3, 0x60, 0xC4];

    /// An MP3 stream: an Info tag frame (optionally with a frame count)
    /// followed by `audio` zero bytes.
    fn mp3_stream(frame: [u8; 4], info_frames: Option<u32>, audio: usize) -> Vec<u8> {
        let mut v = frame.to_vec();
        let side = if frame[1] & 0x08 != 0 { 17 } else { 9 };
        v.extend(std::iter::repeat_n(0u8, side));
        v.extend_from_slice(b"Info");
        match info_frames {
            Some(n) => {
                v.extend_from_slice(&1u32.to_be_bytes());
                v.extend_from_slice(&n.to_be_bytes());
            }
            None => v.extend_from_slice(&0u32.to_be_bytes()),
        }
        // Pad the tag frame to the length its header gives.
        let frame_len = if frame[1] & 0x08 != 0 { 216 } else { 156 };
        v.resize(frame_len, 0);
        v.extend(std::iter::repeat_n(0u8, audio));
        v
    }

    /// The 58-byte MP3 stub header followed by `mp3`.
    fn stub58(mp3: &[u8]) -> Vec<u8> {
        let mut fmt = fmt_body(1, 1, 22_050, 22_050, 1, 8);
        fmt.extend_from_slice(&0u16.to_le_bytes());
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&MP3_STUB_RIFF_SIZE.to_le_bytes());
        v.extend_from_slice(b"WAVE");
        v.extend_from_slice(&chunk(b"fmt ", &fmt));
        v.extend_from_slice(&chunk(b"fact", &0u32.to_le_bytes()));
        v.extend_from_slice(b"data");
        v.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(v.len() as u64, MP3_STUB_LEN);
        v.extend_from_slice(mp3);
        v
    }

    fn fake_frame(inner: &[u8]) -> Vec<u8> {
        let mut v = FAKE_FRAME_MAGIC.to_vec();
        v.extend(std::iter::repeat_n(0x55u8, FAKE_FRAME_LEN as usize - 4));
        v.extend_from_slice(inner);
        v
    }

    // ---- rounding ---------------------------------------------------------

    #[test]
    fn rounding_is_nearest_with_ties_up() {
        // 1 sample at 2000 Hz is exactly 0.5 ms: a tie, rounds up to 1.
        assert_eq!(units_to_ms(1, 2000), Some(1));
        // 1 sample at 3000 Hz is 0.333 ms: down to 0.
        assert_eq!(units_to_ms(1, 3000), Some(0));
        // 2 samples at 3000 Hz is 0.667 ms: up to 1.
        assert_eq!(units_to_ms(2, 3000), Some(1));
        // 3 samples at 2000 Hz is 1.5 ms: a tie, up to 2.
        assert_eq!(units_to_ms(3, 2000), Some(2));
        // Exact values do not move.
        assert_eq!(units_to_ms(22_050, 22_050), Some(1000));
        assert_eq!(units_to_ms(0, 22_050), Some(0));
        assert_eq!(units_to_ms(5, 0), None);
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        // 1 Hz and u32::MAX one-byte samples: ~4.29e12 ms.
        let bytes = riff(&[
            chunk(b"fmt ", &fmt_body(1, 1, 1, 1, 1, 8)),
            // Declared enormous, nothing there: clamped to the file.
            {
                let mut c = b"data".to_vec();
                c.extend_from_slice(&u32::MAX.to_le_bytes());
                c
            },
        ]);
        let info = WavInfo::parse(&bytes).unwrap();
        assert!(info.has_anomaly("data-length-exceeds-file"));
        assert_eq!(info.data_len, 0);
        assert_eq!(info.duration_ms(), Some(0));
        // The arithmetic itself, with the largest inputs a header can state.
        assert_eq!(
            units_to_ms(u64::from(u32::MAX), 1),
            Some(u64::from(u32::MAX) * 1000)
        );
        assert_eq!(units_to_ms(u64::MAX, 1), None, "result beyond u64");
        assert_eq!(units_to_ms(u64::MAX, u64::MAX), Some(1000));
    }

    // ---- plain RIFF -------------------------------------------------------

    #[test]
    fn plain_pcm() {
        let bytes = pcm16(22_050, 1, 44_100);
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.wrapper, Wrapper::None);
        assert_eq!(info.encoding, WavEncoding::Pcm);
        assert_eq!((info.channels, info.sample_rate), (1, 22_050));
        assert_eq!((info.bits_per_sample, info.block_align), (16, 2));
        assert_eq!(info.data_offset, 44);
        assert_eq!(info.data_len, 44_100);
        assert_eq!(info.real_offset, 0);
        assert_eq!(info.duration_ms(), Some(1000));
        assert!(info.anomalies.is_empty(), "{:?}", info.anomalies);
    }

    #[test]
    fn stereo_pcm_and_rounding_boundary() {
        // 44100 Hz stereo 16-bit: 4 bytes per frame. 22 frames = 0.4989 ms.
        let info = WavInfo::parse(&pcm16(44_100, 2, 4 * 22)).unwrap();
        assert_eq!(info.duration_ms(), Some(0));
        // 23 frames = 0.5215 ms: rounds up.
        let info = WavInfo::parse(&pcm16(44_100, 2, 4 * 23)).unwrap();
        assert_eq!(info.duration_ms(), Some(1));
        // A partial frame at the end is ignored.
        let info = WavInfo::parse(&pcm16(44_100, 2, 4 * 44_100 + 3)).unwrap();
        assert_eq!(info.duration_ms(), Some(1000));
    }

    #[test]
    fn eight_bit_pcm_and_unknown_chunks() {
        let bytes = riff(&[
            chunk(b"LIST", &[1, 2, 3]), // odd size: padded
            vec![0],
            chunk(b"fmt ", &fmt_body(1, 1, 8000, 8000, 1, 8)),
            chunk(b"junk", &[0; 6]),
            chunk(b"data", &[0u8; 4000]),
        ]);
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.pre_data_chunks, vec![*b"LIST", *b"junk"]);
        assert_eq!(info.duration_ms(), Some(500));
        assert!(info.anomalies.is_empty(), "{:?}", info.anomalies);
    }

    #[test]
    fn ima_adpcm_by_blocks_and_fact() {
        // 512-byte blocks, mono: 4 + 508 bytes = 1017 samples per block.
        let info = WavInfo::parse(&ima(22_050, 1, 512, 20, None)).unwrap();
        assert_eq!(info.encoding, WavEncoding::ImaAdpcm);
        assert_eq!(
            info.duration_ms(),
            Some(units_to_ms(20 * 1017, 22_050).unwrap())
        );
        // A fact count smaller than the blocks hold wins (trimmed last block).
        let info = WavInfo::parse(&ima(22_050, 1, 512, 20, Some(20_000))).unwrap();
        assert_eq!(info.fact_samples, Some(20_000));
        assert_eq!(info.duration_ms(), units_to_ms(20_000, 22_050));
        assert!(info.anomalies.is_empty());
        // A fact count larger than the blocks hold is ignored.
        let info = WavInfo::parse(&ima(22_050, 1, 512, 20, Some(99_999_999))).unwrap();
        assert!(info.has_anomaly("fact-exceeds-data"));
        assert_eq!(info.duration_ms(), units_to_ms(20 * 1017, 22_050));
        // Stereo: 1024-byte blocks, (1024/2 - 4) * 2 + 1 = 1017 samples.
        let info = WavInfo::parse(&ima(44_100, 2, 1024, 3, None)).unwrap();
        assert_eq!(info.duration_ms(), units_to_ms(3 * 1017, 44_100));
        // Block alignment 0 gives a typed result without a duration.
        let mut b = ima(22_050, 1, 512, 1, None);
        b[32..34].copy_from_slice(&0u16.to_le_bytes());
        let info = WavInfo::parse(&b).unwrap();
        assert_eq!(info.duration_ms(), None);
        assert!(info.has_anomaly("zero-block-align"));
    }

    #[test]
    fn unknown_encoding_keeps_what_is_known() {
        let bytes = riff(&[
            chunk(b"fmt ", &fmt_body(3, 2, 48_000, 384_000, 8, 32)),
            chunk(b"data", &[0u8; 800]),
        ]);
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.encoding, WavEncoding::Other(3));
        assert_eq!(info.encoding.code(), "other-0x0003");
        assert_eq!((info.channels, info.sample_rate), (2, 48_000));
        assert_eq!(info.data_len, 800);
        assert_eq!(info.duration_ms(), None);
    }

    #[test]
    fn extensible_format_uses_the_subformat_tag() {
        let mut fmt = fmt_body(0xFFFE, 1, 22_050, 44_100, 2, 16);
        fmt.extend_from_slice(&22u16.to_le_bytes()); // cbSize
        fmt.extend_from_slice(&16u16.to_le_bytes()); // valid bits
        fmt.extend_from_slice(&4u32.to_le_bytes()); // channel mask
        fmt.extend_from_slice(&1u16.to_le_bytes()); // GUID: PCM
        fmt.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        assert_eq!(fmt.len(), 40);
        let bytes = riff(&[chunk(b"fmt ", &fmt), chunk(b"data", &[0u8; 44_100])]);
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.declared.unwrap().tag, 0xFFFE);
        assert_eq!(info.encoding, WavEncoding::Pcm);
        assert_eq!(info.duration_ms(), Some(1000));
    }

    // ---- wrappers ---------------------------------------------------------

    #[test]
    fn fake_frame_wrapper() {
        let inner = pcm16(22_050, 1, 44_100);
        let bytes = fake_frame(&inner);
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.wrapper, Wrapper::FakeFrame470);
        assert_eq!(info.real_offset, FAKE_FRAME_LEN);
        assert_eq!(info.data_offset, FAKE_FRAME_LEN + 44);
        assert_eq!(info.encoding, WavEncoding::Pcm);
        assert_eq!(info.duration_ms(), Some(1000));
        assert!(info.anomalies.is_empty(), "{:?}", info.anomalies);
        // Without the RIFF behind it.
        let mut bad = fake_frame(&inner);
        bad[470] = b'X';
        assert_eq!(WavInfo::parse(&bad), Err(WavError::FakeFrameWithoutRiff));
        assert!(matches!(
            WavInfo::parse(&bad[..300]),
            Err(WavError::Truncated { .. })
        ));
    }

    #[test]
    fn mp3_stub_58_with_info_frame_count() {
        // 40 frames of 1152 samples at 32 kHz = 1440 ms.
        let bytes = stub58(&mp3_stream(MP3_V1_48K_32, Some(40), 40 * 216));
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.wrapper, Wrapper::Mp3Stub58);
        assert_eq!(info.encoding, WavEncoding::Mp3);
        assert_eq!(info.data_offset, 58);
        assert_eq!(info.declared_data_len, Some(0));
        assert_eq!(info.declared.unwrap().tag, 1);
        assert_eq!((info.channels, info.sample_rate), (1, 32_000));
        assert_eq!(info.avg_bytes_per_sec, 6000);
        let m = info.mp3.unwrap();
        assert!(m.tag_frame);
        assert_eq!(m.tag_frames, Some(40));
        assert_eq!(m.frame_len, Some(144 * 48_000 / 32_000));
        assert_eq!(info.duration_ms(), Some(1440));
        assert!(info.anomalies.is_empty(), "{:?}", info.anomalies);
    }

    #[test]
    fn a_lying_info_frame_count_falls_back_to_the_byte_length() {
        // The tag claims 40 frames (1440 ms) but only 5000 audio bytes follow
        // (833 ms at 48 kbit/s).
        let bytes = stub58(&mp3_stream(MP3_V1_48K_32, Some(40), 5000));
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.duration_ms(), Some(833));
        assert!(info.has_anomaly("mp3-tag-frames-mismatch"));
        assert_eq!(info.mp3.unwrap().tag_frames, Some(40));
        // A variable-bitrate (`Xing`) count cannot be checked and is trusted.
        let mut vbr = bytes.clone();
        let at = vbr.windows(4).position(|w| w == b"Info").unwrap();
        vbr[at..at + 4].copy_from_slice(b"Xing");
        let info = WavInfo::parse(&vbr).unwrap();
        assert!(info.mp3.unwrap().tag_vbr);
        assert_eq!(info.duration_ms(), Some(1440));
        assert!(info.anomalies.is_empty());
        // A count within a few frames of the byte length is trusted.
        let bytes = stub58(&mp3_stream(MP3_V1_48K_32, Some(40), 41 * 216));
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.duration_ms(), Some(1440));
        assert!(info.anomalies.is_empty());
    }

    #[test]
    fn mp3_stub_cbr_without_a_frame_count() {
        // Info tag without a frame count: CBR over the bytes after the first
        // frame. Frame length at 48 kbit/s, 32 kHz: 216 bytes. 6000 audio
        // bytes at 6000 bytes/s = 1 s, plus the rest of the Info frame
        // (216 - 4 - 17 - 4 - 4 = 187... the tag frame itself is skipped).
        let stream = mp3_stream(MP3_V1_48K_32, None, 6000);
        let bytes = stub58(&stream);
        let info = WavInfo::parse(&bytes).unwrap();
        let tag_frame_len = 216u64;
        let audio = stream.len() as u64 - tag_frame_len;
        assert_eq!(
            info.duration_ms(),
            u64::try_from((u128::from(audio) * 8000 + 24_000) / 48_000).ok()
        );
        // Without any Info tag the whole stream counts.
        let mut plain = MP3_V1_48K_32.to_vec();
        plain.extend(std::iter::repeat_n(0xAAu8, 5996));
        let info = WavInfo::parse(&stub58(&plain)).unwrap();
        assert!(!info.mp3.unwrap().tag_frame);
        assert_eq!(info.duration_ms(), Some(1000));
    }

    #[test]
    fn mp3_stub_that_is_not_58_bytes_and_mpeg2() {
        let mut fmt = fmt_body(1, 1, 22_050, 22_050, 1, 8);
        fmt.extend_from_slice(&0u16.to_le_bytes());
        let mut v = riff(&[chunk(b"fmt ", &fmt), {
            let mut c = b"data".to_vec();
            c.extend_from_slice(&0u32.to_le_bytes());
            c
        }]);
        v.extend_from_slice(&mp3_stream(MP3_V2_48K_22, Some(100), 100 * 156));
        let info = WavInfo::parse(&v).unwrap();
        assert_eq!(info.wrapper, Wrapper::Mp3Stub);
        assert_eq!(info.mp3.unwrap().version, MpegVersion::V2);
        assert_eq!(info.sample_rate, 22_050);
        // 100 frames of 576 samples at 22.05 kHz = 2612.2 ms.
        assert_eq!(info.duration_ms(), units_to_ms(57_600, 22_050));
    }

    #[test]
    fn mp3_declared_by_format_tag_and_by_id3() {
        // A real 0x55 format tag with a sized data chunk.
        let stream = mp3_stream(MP3_V1_48K_32, Some(10), 10 * 216);
        let mut fmt = fmt_body(0x55, 1, 32_000, 6000, 1, 0);
        fmt.extend_from_slice(&0u16.to_le_bytes());
        let bytes = riff(&[chunk(b"fmt ", &fmt), chunk(b"data", &stream)]);
        let info = WavInfo::parse(&bytes).unwrap();
        assert_eq!(info.wrapper, Wrapper::None);
        assert_eq!(info.encoding, WavEncoding::Mp3);
        assert_eq!(info.duration_ms(), units_to_ms(11_520, 32_000));

        // A `.bmu` file: `BMU V1.0` then the MP3 stream.
        let mut bmu = BMU_MAGIC.to_vec();
        bmu.extend_from_slice(&mp3_stream(MP3_V1_48K_32, Some(25), 25 * 216));
        let info = WavInfo::parse(&bmu).unwrap();
        assert_eq!(info.wrapper, Wrapper::Bmu8);
        assert_eq!(info.mp3.unwrap().frame_offset, 8);
        assert_eq!(info.data_offset, 8);
        assert_eq!(info.duration_ms(), Some(900));
        assert!(info.anomalies.is_empty());
        // Prefix route agrees; a lone prefix or truncated file is an error.
        assert_eq!(WavInfo::parse_prefix(&bmu, bmu.len() as u64).unwrap(), info);
        assert_eq!(
            WavInfo::parse(&BMU_MAGIC)
                .ok()
                .and_then(|i| i.duration_ms()),
            None
        );

        // Bare MP3 behind an ID3v2 tag of 20 bytes.
        let mut bare = b"ID3\x03\x00\x00\x00\x00\x00\x14".to_vec();
        bare.extend(std::iter::repeat_n(0u8, 20));
        bare.extend_from_slice(&mp3_stream(MP3_V1_48K_32, Some(25), 25 * 216));
        let info = WavInfo::parse(&bare).unwrap();
        assert_eq!(info.wrapper, Wrapper::BareMp3);
        assert_eq!(info.mp3.unwrap().frame_offset, 30);
        assert_eq!(info.duration_ms(), Some(900));
        assert!(info.anomalies.is_empty());
    }

    #[test]
    fn mp3_without_a_frame_or_with_junk() {
        let info = WavInfo::parse(&stub58(&[0u8; 100])).unwrap();
        assert_eq!(info.encoding, WavEncoding::Mp3);
        assert!(info.mp3.is_none());
        assert_eq!(info.duration_ms(), None);
        assert!(info.has_anomaly("mp3-no-frame"));

        let mut junk = vec![0u8; 7];
        junk.extend_from_slice(&mp3_stream(MP3_V1_48K_32, Some(5), 10));
        let info = WavInfo::parse(&stub58(&junk)).unwrap();
        assert!(info.has_anomaly("mp3-leading-junk"));
        assert_eq!(info.mp3.unwrap().frame_offset, 58 + 7);

        // Free-format bitrate: a header but no CBR duration.
        let free = [0xFF, 0xFB, 0x08, 0xC4, 0, 0, 0, 0];
        let info = WavInfo::parse(&stub58(&free)).unwrap();
        assert!(info.has_anomaly("mp3-free-format"));
        assert_eq!(info.duration_ms(), None);
    }

    // ---- lying and truncated headers --------------------------------------

    #[test]
    fn lying_data_length_and_riff_size() {
        let mut b = pcm16(8000, 1, 1600);
        // Declared data larger than the file.
        b[40..44].copy_from_slice(&1_000_000u32.to_le_bytes());
        let info = WavInfo::parse(&b).unwrap();
        assert!(
            info.anomalies
                .iter()
                .any(WavAnomaly::is_data_length_disagreement)
        );
        assert_eq!(info.declared_data_len, Some(1_000_000));
        assert_eq!(info.data_len, 1600);
        assert_eq!(info.duration_ms(), Some(100));
        // Declared data smaller than the file.
        let mut b = pcm16(8000, 1, 1600);
        b[40..44].copy_from_slice(&800u32.to_le_bytes());
        let info = WavInfo::parse(&b).unwrap();
        assert!(info.has_anomaly("trailing-bytes-after-data"));
        assert_eq!(info.duration_ms(), Some(50));
        // Wrong RIFF size.
        let mut b = pcm16(8000, 1, 1600);
        b[4..8].copy_from_slice(&7u32.to_le_bytes());
        let info = WavInfo::parse(&b).unwrap();
        assert!(info.has_anomaly("riff-size-mismatch"));
        // One pad byte after an odd data chunk is not an anomaly.
        let mut b = riff(&[
            chunk(b"fmt ", &fmt_body(1, 1, 8000, 8000, 1, 8)),
            chunk(b"data", &[0u8; 5]),
            vec![0],
        ]);
        let n = u32::try_from(b.len() - 8).unwrap();
        b[4..8].copy_from_slice(&n.to_le_bytes());
        let info = WavInfo::parse(&b).unwrap();
        assert!(info.anomalies.is_empty(), "{:?}", info.anomalies);
    }

    #[test]
    fn zero_fields_give_a_result_without_a_duration() {
        let info = WavInfo::parse(&pcm16(0, 1, 100)).unwrap();
        assert_eq!(info.duration_ms(), None);
        assert!(info.has_anomaly("zero-sample-rate"));
        let info = WavInfo::parse(&pcm16(8000, 0, 100)).unwrap();
        assert!(info.has_anomaly("zero-channels"));
        assert_eq!(info.duration_ms(), None);
        // Zero channels and bits but a block size: fall back to the block.
        let b = riff(&[
            chunk(b"fmt ", &fmt_body(1, 0, 8000, 8000, 2, 0)),
            chunk(b"data", &[0u8; 16_000]),
        ]);
        let info = WavInfo::parse(&b).unwrap();
        assert!(info.has_anomaly("zero-bits-per-sample"));
        assert_eq!(info.duration_ms(), Some(1000));
        // Empty data with nothing after it.
        let info = WavInfo::parse(&pcm16(8000, 1, 0)).unwrap();
        assert!(info.has_anomaly("empty-data"));
        assert_eq!(info.duration_ms(), Some(0));
    }

    #[test]
    fn inconsistent_pcm_block_align_is_reported() {
        let b = riff(&[
            chunk(b"fmt ", &fmt_body(1, 1, 8000, 99, 7, 16)),
            chunk(b"data", &[0u8; 16_000]),
        ]);
        let info = WavInfo::parse(&b).unwrap();
        assert!(info.has_anomaly("block-align-mismatch"));
        assert!(info.has_anomaly("avg-bytes-mismatch"));
        // Duration follows channels and bits, not the block size.
        assert_eq!(info.duration_ms(), Some(1000));
    }

    #[test]
    fn malformed_headers_are_typed_errors() {
        assert_eq!(WavInfo::parse(b""), Err(WavError::TooShort { len: 0 }));
        assert_eq!(WavInfo::parse(b"RIF"), Err(WavError::TooShort { len: 3 }));
        assert!(matches!(
            WavInfo::parse(b"RIFFxxxxWAVE"),
            Err(WavError::NoDataChunk)
        ));
        assert!(matches!(
            WavInfo::parse(b"OggS\0\0\0\0"),
            Err(WavError::BadSignature { .. })
        ));
        let mut b = pcm16(8000, 1, 10);
        b[8..12].copy_from_slice(b"AVI ");
        assert!(matches!(WavInfo::parse(&b), Err(WavError::NotWave { .. })));
        let data_first = riff(&[chunk(b"data", &[0; 4]), chunk(b"fmt ", &[0; 16])]);
        assert_eq!(WavInfo::parse(&data_first), Err(WavError::NoFmtChunk));
        let small_fmt = riff(&[chunk(b"fmt ", &[0; 8]), chunk(b"data", &[0; 4])]);
        assert_eq!(
            WavInfo::parse(&small_fmt),
            Err(WavError::FmtTooShort { size: 8 })
        );
        let no_data = riff(&[chunk(b"fmt ", &[0; 16])]);
        assert_eq!(WavInfo::parse(&no_data), Err(WavError::NoDataChunk));
        // A chunk that claims more than the file has.
        let mut huge = riff(&[chunk(b"fmt ", &[0; 16])]);
        huge.extend_from_slice(b"junk");
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(WavInfo::parse(&huge), Err(WavError::NoDataChunk));
        // Many chunks.
        let many: Vec<Vec<u8>> = (0..70).map(|_| chunk(b"junk", &[])).collect();
        assert_eq!(WavInfo::parse(&riff(&many)), Err(WavError::TooManyChunks));
    }

    #[test]
    fn truncation_at_every_length_never_panics() {
        for bytes in [
            pcm16(22_050, 1, 300),
            fake_frame(&pcm16(22_050, 1, 300)),
            stub58(&mp3_stream(MP3_V1_48K_32, Some(7), 300)),
            ima(22_050, 1, 512, 2, Some(100)),
        ] {
            for n in 0..bytes.len() {
                let _ = WavInfo::parse(&bytes[..n]);
                let _ = WavInfo::parse_prefix(&bytes[..n], bytes.len() as u64);
            }
        }
    }

    // ---- prefix parsing ---------------------------------------------------

    #[test]
    fn prefix_parse_agrees_with_whole_file_parse() {
        let long_mp3 = stub58(&mp3_stream(MP3_V1_48K_32, Some(9000), 200_000));
        let files = [
            pcm16(22_050, 2, 500_000),
            fake_frame(&pcm16(22_050, 1, 200_000)),
            fake_frame(&ima(22_050, 1, 512, 400, Some(300_000))),
            long_mp3,
            stub58(&mp3_stream(MP3_V1_48K_32, None, 90_000)),
        ];
        for f in &files {
            let whole = WavInfo::parse(f).unwrap();
            let n = f.len().min(HEADER_PREFIX_LEN);
            let pre = WavInfo::parse_prefix(&f[..n], f.len() as u64).unwrap();
            assert_eq!(whole, pre);
            // A much shorter prefix that still holds the header gives the
            // same answer.
            let mut small = usize::try_from(whole.data_offset).unwrap() + 80;
            let pre = loop {
                let upto = small.min(f.len());
                match WavInfo::parse_prefix(&f[..upto], f.len() as u64) {
                    Err(WavError::NeedMoreData { needed, .. }) => {
                        small = usize::try_from(needed).unwrap();
                    }
                    other => break other.unwrap(),
                }
            };
            assert_eq!(whole, pre);
        }
    }

    #[test]
    fn prefix_too_short_asks_for_more() {
        let f = fake_frame(&pcm16(22_050, 1, 5000));
        let err = WavInfo::parse_prefix(&f[..100], f.len() as u64).unwrap_err();
        assert!(matches!(err, WavError::NeedMoreData { .. }), "{err:?}");
        if let WavError::NeedMoreData { needed, .. } = err {
            assert!(usize::try_from(needed).unwrap() <= f.len());
            let ok = WavInfo::parse_prefix(&f[..usize::try_from(needed).unwrap()], f.len() as u64);
            assert!(ok.is_ok() || matches!(ok, Err(WavError::NeedMoreData { .. })));
        }
        // The same short input as a whole file is a plain truncation.
        assert!(matches!(
            WavInfo::parse(&f[..100]),
            Err(WavError::Truncated { .. })
        ));
        assert_eq!(
            WavInfo::parse_prefix(&f, 5),
            Err(WavError::PrefixLongerThanFile {
                prefix: f.len() as u64,
                total: 5
            })
        );
    }

    #[test]
    fn header_prefix_len_covers_the_biggest_valid_header() {
        // 470 fake bytes, 64 small chunks before data, an MP3 scan of 1024
        // bytes and the tag counters must all fit.
        assert!(HEADER_PREFIX_LEN as u64 >= FAKE_FRAME_LEN + 12 + 64 * 8 + 40 + MP3_SCAN + 64);
    }

    // ---- proptest ---------------------------------------------------------

    fn arb_valid() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            (1u32..200_000, 1u16..3, 0usize..5000).prop_map(|(r, c, n)| pcm16(r, c, n)),
            (1u32..200_000, 1u16..3, 0usize..5000)
                .prop_map(|(r, c, n)| fake_frame(&pcm16(r, c, n))),
            (
                1u32..200_000,
                1u16..3,
                8u16..2048,
                0usize..8,
                any::<Option<u32>>()
            )
                .prop_map(|(r, c, a, b, f)| ima(r, c, a, b, f)),
            (proptest::option::of(any::<u32>()), 0usize..2000)
                .prop_map(|(f, n)| stub58(&mp3_stream(MP3_V1_48K_32, f, n))),
            (proptest::option::of(any::<u32>()), 0usize..2000).prop_map(|(f, n)| {
                let mut v = BMU_MAGIC.to_vec();
                v.extend(mp3_stream(MP3_V1_48K_32, f, n));
                v
            }),
            (proptest::option::of(any::<u32>()), 0usize..2000)
                .prop_map(|(f, n)| stub58(&mp3_stream(MP3_V2_48K_22, f, n))),
        ]
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..700)) {
            let _ = WavInfo::parse(&data);
            let _ = WavInfo::parse_prefix(&data, data.len() as u64 + 1000);
        }

        #[test]
        fn bmu_shaped_noise_never_panics(tail in proptest::collection::vec(any::<u8>(), 0..400)) {
            let mut data = BMU_MAGIC.to_vec();
            data.extend_from_slice(&tail);
            let _ = WavInfo::parse(&data);
            let _ = WavInfo::parse_prefix(&data, data.len() as u64 + 1000);
        }

        #[test]
        fn riff_shaped_noise_never_panics(
            tail in proptest::collection::vec(any::<u8>(), 0..300),
            wrapper in any::<bool>(),
        ) {
            let mut data = if wrapper { fake_frame(b"RIFF") } else { b"RIFF".to_vec() };
            data.extend_from_slice(&tail);
            let _ = WavInfo::parse(&data);
            let mut data = if wrapper { fake_frame(b"RIFF\0\0\0\0WAVE") } else { b"RIFF\0\0\0\0WAVE".to_vec() };
            data.extend_from_slice(&tail);
            let _ = WavInfo::parse(&data);
        }

        #[test]
        fn mutated_valid_files_never_panic(
            mut bytes in arb_valid(),
            flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..8),
            cut in any::<usize>(),
        ) {
            if !bytes.is_empty() {
                for (at, v) in flips {
                    let len = bytes.len();
                    bytes[at % len] = v;
                }
            }
            let total = bytes.len() as u64;
            let n = cut % (bytes.len() + 1);
            let whole = WavInfo::parse(&bytes);
            let _ = WavInfo::parse_prefix(&bytes[..n], total);
            // When the prefix route succeeds it agrees with the whole file.
            let p = bytes.len().min(HEADER_PREFIX_LEN);
            if let (Ok(a), Ok(b)) = (&whole, WavInfo::parse_prefix(&bytes[..p], total)) {
                prop_assert_eq!(a, &b);
            }
            if let Ok(info) = whole {
                // Whatever the header lies about, the clamped data fits the file.
                prop_assert!(info.data_offset.saturating_add(info.data_len) <= total.max(info.data_offset));
                let _ = info.duration_ms();
            }
        }

        #[test]
        fn pcm_duration_matches_exact_rational(
            rate in 1u32..=192_000,
            frames in 0usize..40_000,
        ) {
            let info = WavInfo::parse(&pcm16(rate, 1, frames * 2)).unwrap();
            let exact_num = frames as u128 * 1000;
            let want = (exact_num * 2 + u128::from(rate)) / (2 * u128::from(rate));
            prop_assert_eq!(info.duration_ms(), Some(u64::try_from(want).unwrap()));
        }
    }
}
