// SPDX-License-Identifier: GPL-3.0-or-later

//! Lazy audio conversion into a small, independent cache. The source digest
//! and converter version identify output bytes; the adjacent index records
//! which profile, resref and provider requested them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cotoroid_formats::wav::{WavEncoding, WavInfo};
use serde::{Deserialize, Serialize};

use crate::sha256_hex;

/// Version of the audio conversion rules.
pub const AUDIO_CONVERTER_VERSION: u32 = 1;
const AUDIO_INDEX_FORMAT: &str = "cotoroid-audio-cache-index/1";
static AUDIO_INDEX_LOCK: Mutex<()> = Mutex::new(());

/// Audio conversion or cache error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AudioError {
    /// Header parsing failed.
    #[error("audio WAV: {0}")]
    Wav(#[from] cotoroid_formats::wav::WavError),
    /// Audio type is unsupported.
    #[error("unsupported audio encoding: {0}")]
    Unsupported(String),
    /// Input is malformed or internally inconsistent.
    #[error("malformed audio: {0}")]
    Malformed(&'static str),
    /// An I/O operation failed.
    #[error("{op} {path}: {message}")]
    Io {
        op: &'static str,
        path: String,
        message: String,
    },
    /// The private audio index could not be read or written.
    #[error("audio index: {0}")]
    Index(String),
}

fn io_error(op: &'static str, path: &Path, error: std::io::Error) -> AudioError {
    AudioError::Io {
        op,
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

/// Encoding of the cached audio file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioOutputEncoding {
    /// MPEG audio stream in an `.mp3` file.
    Mp3,
    /// PCM WAV file.
    WavPcm,
}

/// A prepared audio file and the provenance of the request that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioAsset {
    /// Absolute path to the cached file.
    pub path: PathBuf,
    /// Cached file format.
    pub encoding: AudioOutputEncoding,
    /// SHA-256 of the source bytes.
    pub source_sha256: String,
    /// Profile passed to [`AudioCache::new`].
    pub profile: String,
    /// Lowercase resource reference.
    pub resref: String,
    /// Provider provenance supplied by the caller.
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AudioIndex {
    format: String,
    converter_version: u32,
    profile: String,
    entries: BTreeMap<String, AudioIndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AudioIndexEntry {
    source_sha256: String,
    output_sha256: String,
    output_bytes: u64,
    resref: String,
    provider: String,
    file: String,
    encoding: AudioOutputEncoding,
}

/// A lazy cache for audio under `<root>/<profile>/audio`.
#[derive(Debug, Clone)]
pub struct AudioCache {
    dir: PathBuf,
    profile: String,
}

impl AudioCache {
    /// Creates a cache rooted at `<root>/<profile>/audio`.
    #[must_use]
    pub fn new(root: PathBuf, profile: String) -> Self {
        Self {
            dir: root.join(&profile).join("audio"),
            profile,
        }
    }

    /// Converts and caches an audio resource on first use.
    ///
    /// `provider` is retained verbatim as source provenance. The filename is
    /// keyed by the source digest and converter version, so replacing one
    /// resource cannot invalidate model or texture cache indexes.
    pub fn prepare(
        &self,
        resref: &str,
        provider: &str,
        bytes: &[u8],
    ) -> Result<AudioAsset, AudioError> {
        let _index_guard = AUDIO_INDEX_LOCK
            .lock()
            .map_err(|_| AudioError::Index("audio index lock poisoned".to_owned()))?;
        let resref = resref.to_ascii_lowercase();
        let source_sha256 = sha256_hex(bytes);
        std::fs::create_dir_all(&self.dir).map_err(|e| io_error("create dir", &self.dir, e))?;
        let index_path = self.dir.join("audio-index.json");
        let mut index = match std::fs::read(&index_path) {
            Ok(bytes) => serde_json::from_slice::<AudioIndex>(&bytes)
                .ok()
                .filter(|i| {
                    i.format == AUDIO_INDEX_FORMAT
                        && i.converter_version == AUDIO_CONVERTER_VERSION
                        && i.profile == self.profile
                })
                .unwrap_or_else(|| AudioIndex::new(&self.profile)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => AudioIndex::new(&self.profile),
            Err(e) => return Err(io_error("read", &index_path, e)),
        };
        let provenance_key = format!("{}\n{}\n{}", source_sha256, resref, provider);
        if let Some((encoding, path)) = index
            .entries
            .get(&provenance_key)
            .filter(|entry| entry.source_sha256 == source_sha256)
            .and_then(|entry| {
                self.valid_cached_entry(&source_sha256, entry)
                    .map(|path| (entry.encoding, path))
            })
        {
            return Ok(AudioAsset {
                path,
                encoding,
                source_sha256,
                profile: self.profile.clone(),
                resref,
                provider: provider.to_owned(),
            });
        }
        let cached = index
            .entries
            .values()
            .filter(|entry| entry.source_sha256 == source_sha256)
            .find_map(|entry| {
                self.valid_cached_entry(&source_sha256, entry)
                    .map(|path| (entry.clone(), path))
            });
        if let Some((existing, path)) = cached {
            index.entries.insert(
                provenance_key,
                AudioIndexEntry {
                    source_sha256: source_sha256.clone(),
                    output_sha256: existing.output_sha256,
                    output_bytes: existing.output_bytes,
                    resref: resref.clone(),
                    provider: provider.to_owned(),
                    file: existing.file,
                    encoding: existing.encoding,
                },
            );
            self.write_index(&index_path, &index)?;
            return Ok(AudioAsset {
                path,
                encoding: existing.encoding,
                source_sha256,
                profile: self.profile.clone(),
                resref,
                provider: provider.to_owned(),
            });
        }

        let (payload, encoding) = convert_audio(bytes)?;
        let ext = match encoding {
            AudioOutputEncoding::Mp3 => "mp3",
            AudioOutputEncoding::WavPcm => "wav",
        };
        let file_name = format!("{source_sha256}-v{AUDIO_CONVERTER_VERSION}.{ext}");
        let path = self.dir.join(&file_name);
        let expected_output_sha256 = sha256_hex(&payload);
        let output_is_valid = std::fs::read(&path).ok().is_some_and(|existing| {
            existing.len() == payload.len() && sha256_hex(&existing) == expected_output_sha256
        });
        if !output_is_valid {
            write_atomic(&path, &payload)?;
        }
        index.entries.insert(
            provenance_key,
            AudioIndexEntry {
                source_sha256: source_sha256.clone(),
                output_sha256: expected_output_sha256,
                output_bytes: payload.len() as u64,
                resref: resref.clone(),
                provider: provider.to_owned(),
                file: file_name,
                encoding,
            },
        );
        self.write_index(&index_path, &index)?;
        Ok(AudioAsset {
            path,
            encoding,
            source_sha256,
            profile: self.profile.clone(),
            resref,
            provider: provider.to_owned(),
        })
    }

    fn valid_cached_entry(&self, source_sha256: &str, entry: &AudioIndexEntry) -> Option<PathBuf> {
        let ext = match entry.encoding {
            AudioOutputEncoding::Mp3 => "mp3",
            AudioOutputEncoding::WavPcm => "wav",
        };
        let expected_name = format!("{source_sha256}-v{AUDIO_CONVERTER_VERSION}.{ext}");
        if entry.file != expected_name || entry.output_sha256.len() != 64 {
            return None;
        }
        let path = self.dir.join(&entry.file);
        let bytes = std::fs::read(&path).ok()?;
        (bytes.len() as u64 == entry.output_bytes && sha256_hex(&bytes) == entry.output_sha256)
            .then_some(path)
    }

    fn write_index(&self, path: &Path, index: &AudioIndex) -> Result<(), AudioError> {
        let serialized =
            serde_json::to_vec_pretty(index).map_err(|e| AudioError::Index(e.to_string()))?;
        write_atomic(path, &serialized)
    }
}

impl AudioIndex {
    fn new(profile: &str) -> Self {
        Self {
            format: AUDIO_INDEX_FORMAT.to_owned(),
            converter_version: AUDIO_CONVERTER_VERSION,
            profile: profile.to_owned(),
            entries: BTreeMap::new(),
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), AudioError> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, bytes).map_err(|e| io_error("write", &temp, e))?;
    std::fs::rename(&temp, path).map_err(|e| io_error("rename", path, e))
}

/// Converts an in-memory audio resource without reading or writing the cache.
///
/// This is useful for validating untrusted source bytes independently of
/// cache I/O, including in fuzz targets. WAV inputs are decoded or normalized
/// to PCM WAV; recognized MPEG inputs return their stream payload as MP3.
pub fn convert_audio(source: &[u8]) -> Result<(Vec<u8>, AudioOutputEncoding), AudioError> {
    let info = WavInfo::parse(source)?;
    let start = usize::try_from(info.data_offset)
        .map_err(|_| AudioError::Malformed("audio offset overflow"))?;
    let len = usize::try_from(info.data_len)
        .map_err(|_| AudioError::Malformed("audio length overflow"))?;
    let end = start
        .checked_add(len)
        .ok_or(AudioError::Malformed("audio range overflow"))?;
    let payload = source
        .get(start..end)
        .ok_or(AudioError::Malformed("audio range exceeds source"))?;
    match info.encoding {
        WavEncoding::Mp3 => Ok((payload.to_vec(), AudioOutputEncoding::Mp3)),
        WavEncoding::Pcm => {
            let fmt = info
                .declared
                .ok_or(AudioError::Malformed("PCM format chunk missing"))?;
            if fmt.channels == 0
                || fmt.sample_rate == 0
                || fmt.bits_per_sample == 0
                || fmt.bits_per_sample % 8 != 0
                || fmt.channels > 2
                || !matches!(fmt.bits_per_sample, 8 | 16 | 24 | 32)
            {
                return Err(AudioError::Malformed("invalid PCM format"));
            }
            let frame_size = usize::from(fmt.channels)
                .checked_mul(usize::from(fmt.bits_per_sample / 8))
                .ok_or(AudioError::Malformed("PCM frame size overflow"))?;
            if frame_size == 0 {
                return Err(AudioError::Malformed("zero PCM frame size"));
            }
            let data = &payload[..payload.len() / frame_size * frame_size];
            let wav = pcm_wav(fmt.channels, fmt.sample_rate, fmt.bits_per_sample, data)?;
            Ok((wav, AudioOutputEncoding::WavPcm))
        }
        WavEncoding::ImaAdpcm => {
            let fmt = info
                .declared
                .ok_or(AudioError::Malformed("IMA format chunk missing"))?;
            if fmt.effective_tag != 0x11 {
                return Err(AudioError::Unsupported(
                    "Xbox IMA ADPCM tag 0x69".to_owned(),
                ));
            }
            let pcm = decode_ima(
                payload,
                fmt.channels,
                fmt.sample_rate,
                fmt.block_align,
                info.fact_samples,
            )?;
            let wav = pcm_wav(fmt.channels, fmt.sample_rate, 16, &pcm)?;
            Ok((wav, AudioOutputEncoding::WavPcm))
        }
        WavEncoding::Other(tag) => Err(AudioError::Unsupported(format!("WAVE tag 0x{tag:04x}"))),
        _ => Err(AudioError::Unsupported(
            "unrecognized WAV encoding".to_owned(),
        )),
    }
}

fn pcm_wav(channels: u16, sample_rate: u32, bits: u16, data: &[u8]) -> Result<Vec<u8>, AudioError> {
    let align = channels
        .checked_mul(bits / 8)
        .filter(|v| *v != 0)
        .ok_or(AudioError::Malformed("invalid PCM block alignment"))?;
    let byte_rate = sample_rate
        .checked_mul(u32::from(align))
        .ok_or(AudioError::Malformed("PCM byte rate overflow"))?;
    let data_len = u32::try_from(data.len())
        .map_err(|_| AudioError::Malformed("PCM payload exceeds WAV limit"))?;
    let padding = data_len & 1;
    let riff_len = data_len
        .checked_add(36 + padding)
        .ok_or(AudioError::Malformed("PCM WAV exceeds RIFF limit"))?;
    let mut out = Vec::with_capacity(44 + data.len() + padding as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(data);
    if padding != 0 {
        out.push(0);
    }
    Ok(out)
}

const IMA_INDEX: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
const IMA_STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

fn decode_nibble(predictor: &mut i32, index: &mut usize, nibble: u8) -> i16 {
    let step = IMA_STEP[*index];
    let mut diff = step >> 3;
    if nibble & 1 != 0 {
        diff += step >> 2;
    }
    if nibble & 2 != 0 {
        diff += step >> 1;
    }
    if nibble & 4 != 0 {
        diff += step;
    }
    *predictor = (*predictor + if nibble & 8 != 0 { -diff } else { diff })
        .clamp(i16::MIN as i32, i16::MAX as i32);
    *index = (*index as i32 + IMA_INDEX[nibble as usize]).clamp(0, 88) as usize;
    *predictor as i16
}

fn decode_ima(
    data: &[u8],
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    fact: Option<u32>,
) -> Result<Vec<u8>, AudioError> {
    let channels = usize::from(channels);
    let block_align = usize::from(block_align);
    if !(channels == 1 || channels == 2) || sample_rate == 0 || block_align < channels * 4 {
        return Err(AudioError::Malformed("invalid IMA format"));
    }
    let max_samples = (block_align - channels * 4)
        .checked_mul(2)
        .and_then(|n| n.checked_div(channels))
        .and_then(|n| n.checked_add(1))
        .ok_or(AudioError::Malformed("IMA block size overflow"))?;
    let wanted = fact
        .filter(|samples| *samples > 0)
        .map_or(usize::MAX, |f| usize::try_from(f).unwrap_or(usize::MAX));
    let mut samples: Vec<Vec<i16>> = (0..channels).map(|_| Vec::new()).collect();
    for block in data.chunks(block_align) {
        if block.len() < channels * 4 {
            return Err(AudioError::Malformed("truncated IMA block header"));
        }
        let block_start = samples[0].len();
        let mut pred = Vec::with_capacity(channels);
        let mut idx = Vec::with_capacity(channels);
        for ch in 0..channels {
            let p = ch * 4;
            pred.push(i32::from(i16::from_le_bytes([block[p], block[p + 1]])));
            if block[p + 2] > 88 {
                return Err(AudioError::Malformed("IMA step index out of range"));
            }
            idx.push(usize::from(block[p + 2]));
            samples[ch].push(pred[ch] as i16);
        }
        let body = &block[channels * 4..];
        if channels == 1 {
            for &byte in body {
                for nib in [byte & 0x0f, byte >> 4] {
                    samples[0].push(decode_nibble(&mut pred[0], &mut idx[0], nib));
                }
            }
        } else {
            for group in body.chunks(8) {
                let mut channel_values = [Vec::new(), Vec::new()];
                for ch in 0..2 {
                    for &byte in group.get(ch * 4..(ch + 1) * 4).unwrap_or(&[]) {
                        channel_values[ch].push(decode_nibble(
                            &mut pred[ch],
                            &mut idx[ch],
                            byte & 0x0f,
                        ));
                        channel_values[ch].push(decode_nibble(
                            &mut pred[ch],
                            &mut idx[ch],
                            byte >> 4,
                        ));
                    }
                }
                let n = channel_values[0].len().min(channel_values[1].len());
                for (&left, &right) in channel_values[0]
                    .iter()
                    .zip(channel_values[1].iter())
                    .take(n)
                {
                    samples[0].push(left);
                    samples[1].push(right);
                }
            }
        }
        for channel in &mut samples {
            channel.truncate(block_start.saturating_add(max_samples));
        }
    }
    let available_frames = samples.first().map_or(0, Vec::len);
    let frames = if wanted <= available_frames {
        wanted
    } else {
        available_frames
    };
    let mut pcm = Vec::with_capacity(frames.saturating_mul(channels).saturating_mul(2));
    for frame in 0..frames {
        for channel in &samples {
            pcm.extend_from_slice(&channel[frame].to_le_bytes());
        }
    }
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::wav::WavInfo;
    use proptest::prelude::*;

    #[allow(clippy::too_many_arguments)]
    fn riff(
        tag: u16,
        channels: u16,
        rate: u32,
        align: u16,
        bits: u16,
        extra: &[u8],
        data: &[u8],
        fact: Option<u32>,
    ) -> Vec<u8> {
        let mut chunks = Vec::new();
        chunks.extend_from_slice(b"fmt ");
        chunks.extend_from_slice(&(16u32 + extra.len() as u32).to_le_bytes());
        chunks.extend_from_slice(&tag.to_le_bytes());
        chunks.extend_from_slice(&channels.to_le_bytes());
        chunks.extend_from_slice(&rate.to_le_bytes());
        chunks.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
        chunks.extend_from_slice(&align.to_le_bytes());
        chunks.extend_from_slice(&bits.to_le_bytes());
        chunks.extend_from_slice(extra);
        if let Some(n) = fact {
            chunks.extend_from_slice(b"fact");
            chunks.extend_from_slice(&4u32.to_le_bytes());
            chunks.extend_from_slice(&n.to_le_bytes());
        }
        chunks.extend_from_slice(b"data");
        chunks.extend_from_slice(&(data.len() as u32).to_le_bytes());
        chunks.extend_from_slice(data);
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(4u32 + chunks.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(&chunks);
        out
    }

    #[test]
    fn pcm_and_fake_frame_are_normalized_to_plain_wav() {
        let plain = riff(1, 1, 8000, 2, 16, &[], &[1, 0, 2, 0], None);
        let mut wrapped = vec![0u8; 470];
        wrapped[..4].copy_from_slice(&[0xff, 0xf3, 0x60, 0xc4]);
        wrapped.extend_from_slice(&plain);
        let (wav, encoding) = convert_audio(&wrapped).unwrap();
        assert_eq!(encoding, AudioOutputEncoding::WavPcm);
        assert_eq!(WavInfo::parse(&wav).unwrap().encoding, WavEncoding::Pcm);
        assert_eq!(&wav[44..], &[1, 0, 2, 0]);
    }

    #[test]
    fn mp3_stub_extracts_only_payload() {
        let mp3 = [0xff, 0xfb, 0x90, 0x64, 0, 0, 0, 0];
        let mut stub = Vec::new();
        stub.extend_from_slice(b"RIFF");
        stub.extend_from_slice(&50u32.to_le_bytes());
        stub.extend_from_slice(b"WAVEfmt ");
        stub.extend_from_slice(&18u32.to_le_bytes());
        stub.extend_from_slice(&1u16.to_le_bytes());
        stub.extend_from_slice(&1u16.to_le_bytes());
        stub.extend_from_slice(&8000u32.to_le_bytes());
        stub.extend_from_slice(&0u32.to_le_bytes());
        stub.extend_from_slice(&1u16.to_le_bytes());
        stub.extend_from_slice(&8u16.to_le_bytes());
        stub.extend_from_slice(&0u16.to_le_bytes());
        stub.extend_from_slice(b"fact");
        stub.extend_from_slice(&4u32.to_le_bytes());
        stub.extend_from_slice(&0u32.to_le_bytes());
        stub.extend_from_slice(b"data");
        stub.extend_from_slice(&0u32.to_le_bytes());
        stub.extend_from_slice(&mp3);
        let (out, kind) = convert_audio(&stub).unwrap();
        assert_eq!(kind, AudioOutputEncoding::Mp3);
        assert_eq!(out, mp3);
    }

    #[test]
    fn bare_mpeg_is_cached_as_mp3_and_xbox_ima_is_rejected() {
        let mp3 = [0xff, 0xfb, 0x90, 0x64, 0, 0, 0, 0];
        let (out, kind) = convert_audio(&mp3).unwrap();
        assert_eq!(kind, AudioOutputEncoding::Mp3);
        assert_eq!(out, mp3);

        let xbox = riff(0x69, 1, 22050, 8, 4, &[2, 0, 9, 0], &[0; 8], Some(1));
        assert!(matches!(
            convert_audio(&xbox),
            Err(AudioError::Unsupported(_))
        ));
    }

    #[test]
    fn malformed_short_inputs_return_errors() {
        assert!(convert_audio(b"RIFF").is_err());
        let ima_without_channel_header =
            riff(0x11, 1, 22050, 8, 4, &[2, 0, 9, 0], &[1, 2, 3], None);
        assert!(matches!(
            convert_audio(&ima_without_channel_header),
            Err(AudioError::Malformed(_))
        ));
    }

    #[test]
    fn ima_decodes_a_partial_final_mono_block() {
        let mut data = Vec::new();
        data.extend_from_slice(&123i16.to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data.push(0x21);
        let input = riff(0x11, 1, 22050, 8, 4, &[2, 0, 9, 0], &data, None);
        let (output, _) = convert_audio(&input).unwrap();
        let samples: Vec<i16> = output[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| i16::from_le_bytes([s[0], s[1]]))
            .collect();
        assert_eq!(samples, [123, 124, 127]);
    }

    #[test]
    fn ima_zero_or_excessive_fact_is_ignored_and_all_blocks_decode() {
        let mut data = Vec::new();
        for predictor in [100i16, 200i16] {
            data.extend_from_slice(&predictor.to_le_bytes());
            data.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        }
        for fact in [None, Some(0), Some(99)] {
            let input = riff(0x11, 1, 22050, 8, 4, &[2, 0, 9, 0], &data, fact);
            let (output, _) = convert_audio(&input).unwrap();
            let info = WavInfo::parse(&output).unwrap();
            assert_eq!(info.data_len, 36);
            let samples: Vec<i16> = output[44..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes([s[0], s[1]]))
                .collect();
            assert_eq!(samples[0], 100);
            assert_eq!(samples[9], 200);
        }
    }

    proptest! {
        #[test]
        fn arbitrary_short_inputs_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
            let _ = convert_audio(&bytes);
        }
    }

    #[test]
    fn ima_decodes_stereo_interleaved_and_trims_to_fact() {
        let mut data = Vec::new();
        data.extend_from_slice(&100i16.to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(&(-100i16).to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(&[0x11, 0, 0, 0, 0x99, 0, 0, 0]);
        let wav = riff(0x11, 2, 22050, 16, 4, &[2, 0, 9, 0], &data, Some(3));
        let (out, _) = convert_audio(&wav).unwrap();
        let info = WavInfo::parse(&out).unwrap();
        assert_eq!(info.channels, 2);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.data_len, 12);
        let pcm: Vec<i16> = out[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| i16::from_le_bytes([s[0], s[1]]))
            .collect();
        assert_eq!(&pcm[..6], &[100, -100, 101, -101, 102, -102]);
    }

    #[test]
    fn cache_is_content_addressed_and_keeps_separate_provenance() {
        let temp = tempfile::tempdir().unwrap();
        let cache = AudioCache::new(temp.path().to_path_buf(), "k1-patched".into());
        let wav = riff(1, 1, 8000, 2, 16, &[], &[1, 0], None);
        let a = cache.prepare("VoiceA", "provider-one", &wav).unwrap();
        let b = cache.prepare("voicea", "provider-two", &wav).unwrap();
        assert_eq!(a.path, b.path);
        assert_eq!(a.resref, "voicea");
        std::fs::write(&a.path, b"stale bytes").unwrap();
        let repaired = cache.prepare("voicea", "provider-two", &wav).unwrap();
        assert_eq!(
            std::fs::read(repaired.path).unwrap(),
            convert_audio(&wav).unwrap().0
        );
        let index: AudioIndex =
            serde_json::from_slice(&std::fs::read(cache.dir.join("audio-index.json")).unwrap())
                .unwrap();
        assert_eq!(index.entries.len(), 2);
        assert!(index.entries.values().any(|e| e.provider == "provider-one"));
    }
}
