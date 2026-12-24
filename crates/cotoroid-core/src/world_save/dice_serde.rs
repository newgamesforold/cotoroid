// SPDX-License-Identifier: GPL-3.0-or-later

//! Serde for the combat dice's generator as its exact position (ADR-0022
//! decision 11: the dice are `(seed, word position)`; ADR-0031).

use cotoroid_rules::SeededDice;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::rng_serde::RngPosition;

/// `#[serde(with = "...")]` serializer.
///
/// # Errors
///
/// The serializer's.
pub fn serialize<S: Serializer>(dice: &SeededDice, s: S) -> Result<S::Ok, S::Error> {
    RngPosition::of(dice.generator()).serialize(s)
}

/// `#[serde(with = "...")]` deserializer.
///
/// # Errors
///
/// The deserializer's.
pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SeededDice, D::Error> {
    RngPosition::deserialize(d).map(|p| SeededDice::from_generator(p.generator()))
}
