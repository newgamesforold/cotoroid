// SPDX-License-Identifier: GPL-3.0-or-later
//! The run's play time and the clock reads a save is stamped with
//! (ADR-0031 amendment 48, ADR-0068).
//!
//! The simulation never reads the clock (AGENTS.md rule 6); the host does.
//! A world's play time is the play time of the save it was loaded from (0 for
//! a new game or a save without one) plus the wall time since it was loaded
//! or started. Time with a menu open counts: the clock is the player's
//! time at the game, not the core's ticks. A load or a new start resets both.

use cotoroid_core::world_save::HostStamp;
use std::time::{Duration, Instant};

/// A PNG thumbnail and its width and height.
pub type Picture = (Vec<u8>, u32, u32);

/// Play time kept for one loaded or started world.
#[derive(Debug, Clone, Copy)]
pub struct PlayClock {
    /// Seconds of play before this world was loaded.
    base: u64,
    /// When this world was loaded or started.
    since: Instant,
}

impl PlayClock {
    /// A clock that starts at `base` seconds when `since`.
    #[must_use]
    pub fn starting(base: u64, since: Instant) -> Self {
        Self { base, since }
    }

    /// A clock that starts now at `base` seconds.
    #[must_use]
    pub fn starting_now(base: u64) -> Self {
        Self::starting(base, now())
    }

    /// Whole seconds of play at `at`.
    #[must_use]
    pub fn seconds_at(&self, at: Instant) -> u64 {
        self.base
            .saturating_add(at.saturating_duration_since(self.since).as_secs())
    }

    /// Whole seconds of play now.
    #[must_use]
    pub fn seconds(&self) -> u64 {
        self.seconds_at(now())
    }
}

/// The monotonic clock.
#[allow(clippy::disallowed_methods)] // the host measures play time; the core never reads a clock
fn now() -> Instant {
    Instant::now()
}

/// Seconds since 1970-01-01 UTC by the system clock, for a save's date.
#[must_use]
#[allow(clippy::disallowed_methods)] // the host stamps the save date; the core never reads a clock
pub fn unix_seconds_now() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d: Duration| d.as_secs())
}

/// Puts the host's stamp on `save`. A thumbnail the container refuses is left
/// off and the save still gets its date and play time; the reason is returned
/// for a warning. A save is never refused for its picture.
pub fn stamp_save(
    save: &mut cotoroid_save::native::NativeSave,
    mut stamp: HostStamp,
) -> Option<String> {
    let refused = stamp.clone().apply(save).err()?;
    stamp.thumbnail = None;
    let _ = stamp.apply(save);
    Some(refused.to_string())
}

/// Seconds since the epoch of a header's `saved_at` (`YYYY-MM-DDTHH:MM:SSZ`,
/// as `rfc3339_utc` writes it); `None` for any other text.
#[must_use]
pub fn unix_from_rfc3339(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // the tests build clocks from real instants
mod tests {
    use super::*;
    use cotoroid_save::native::rfc3339_utc;

    #[test]
    fn play_time_is_the_loaded_base_plus_the_time_since_the_load() {
        let t0 = Instant::now();
        let clock = PlayClock::starting(3600, t0);
        assert_eq!(clock.seconds_at(t0), 3600);
        assert_eq!(clock.seconds_at(t0 + Duration::from_millis(90_900)), 3690);
    }

    #[test]
    fn a_new_game_starts_at_zero() {
        let t0 = Instant::now();
        assert_eq!(
            PlayClock::starting(0, t0).seconds_at(t0 + Duration::from_secs(5)),
            5
        );
    }

    #[test]
    fn a_load_resets_base_and_start() {
        let t0 = Instant::now();
        let first = PlayClock::starting(100, t0);
        let t1 = t0 + Duration::from_secs(50);
        assert_eq!(first.seconds_at(t1), 150);
        // Loading a save that says 40 s starts again from it, not from 150.
        let second = PlayClock::starting(40, t1);
        assert_eq!(second.seconds_at(t1), 40);
        assert_eq!(second.seconds_at(t1 + Duration::from_secs(2)), 42);
    }

    #[test]
    fn a_time_before_the_start_does_not_go_backwards() {
        let t0 = Instant::now();
        let clock = PlayClock::starting(7, t0 + Duration::from_secs(10));
        assert_eq!(clock.seconds_at(t0), 7);
    }

    #[test]
    fn the_save_date_reads_back_as_written() {
        for s in [0, 86_399, 951_782_400, 1_797_516_189, 4_102_444_800] {
            assert_eq!(unix_from_rfc3339(&rfc3339_utc(s)), Some(s), "{s}");
        }
        assert_eq!(unix_from_rfc3339("tomorrow"), None);
        assert_eq!(unix_from_rfc3339("2026-13-17T14:03:09Z"), None);
        assert_eq!(unix_from_rfc3339("2026-12-17T14:03:09+"), None);
    }

    fn synthetic_save() -> cotoroid_save::native::NativeSave {
        cotoroid_core::world_save::save_world(
            &cotoroid_core::World::synthetic(1),
            &cotoroid_core::world_save::SaveInfo {
                profile: "synthetic".into(),
                ..Default::default()
            },
        )
        .expect("save")
    }

    #[test]
    fn a_save_carries_its_date_and_play_time() {
        let mut save = synthetic_save();
        let stamp = HostStamp {
            unix_seconds: Some(1_797_516_189),
            play_seconds: Some(3725),
            thumbnail: None,
        };
        assert_eq!(stamp_save(&mut save, stamp), None);
        assert_eq!(
            save.header.saved_at.as_deref(),
            Some("2026-12-17T14:03:09Z")
        );
        assert_eq!(save.header.play_seconds, Some(3725));
        assert!(save.thumbnail.is_none());
    }

    #[test]
    fn a_refused_thumbnail_leaves_the_save_with_its_date_and_without_a_picture() {
        let mut save = synthetic_save();
        let stamp = HostStamp {
            unix_seconds: Some(1_797_516_189),
            play_seconds: Some(9),
            thumbnail: Some((vec![1, 2, 3], 0, 0)),
        };
        assert!(stamp_save(&mut save, stamp).is_some());
        assert_eq!(save.header.play_seconds, Some(9));
        assert!(save.header.saved_at.is_some());
        assert!(save.thumbnail.is_none());
        assert!(save.header.thumbnail.is_none());
    }

    #[test]
    fn the_system_clock_gives_a_recent_date() {
        assert!(unix_seconds_now().is_some_and(|s| s > 1_700_000_000));
    }
}
