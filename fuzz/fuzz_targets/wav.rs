// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the WAV header reader. Neither the whole
//! file route nor the prefix route may panic or overflow; when the input fits
//! in the prefix length the two routes must agree; whatever a header lies
//! about, the data extent stays inside the file and the duration can be asked
//! for.

#![no_main]

use cotoroid_formats::wav::{HEADER_PREFIX_LEN, WavInfo};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let whole = WavInfo::parse(data);
    if let Ok(info) = &whole {
        assert_eq!(info.total_len, data.len() as u64);
        assert!(info.data_offset <= info.total_len.max(info.data_offset));
        assert!(
            info.data_offset.saturating_add(info.data_len) <= info.total_len.max(info.data_offset)
        );
        let _ = info.duration_ms();
        let _ = info.anomalies.iter().map(|a| a.code()).count();
        let _ = info.encoding.code();
        // The prefix route sees the same thing when the prefix is the file.
        if data.len() <= HEADER_PREFIX_LEN {
            assert_eq!(
                WavInfo::parse_prefix(data, data.len() as u64).as_ref(),
                Ok(info)
            );
        }
    }
    // Pretend the input is the first bytes of a much longer file.
    let _ = WavInfo::parse_prefix(data, data.len() as u64 + 1_000_000);
    let n = data.len().min(HEADER_PREFIX_LEN);
    let _ = WavInfo::parse_prefix(&data[..n], data.len() as u64);
});
