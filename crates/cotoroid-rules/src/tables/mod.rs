// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed rows for each rules table. Loaders are crate-private; the public
//! entry point is [`crate::RulesTables`].

pub mod autobalance;
pub mod baseitems;
pub mod classes;
pub mod columns;
pub mod creatures;
pub mod difficulty;
pub mod exp;
pub mod feats;
pub mod skills;
pub mod spells;
