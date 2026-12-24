// SPDX-License-Identifier: GPL-3.0-or-later

//! The real minigames (ADR-0049): integer state played tick by tick.
//!
//! No `f32` or `f64` lives here outside `assets.rs`, `compile.rs` and the
//! conversion helpers of `fixed.rs` (ADR-0049 decision 4).

pub mod assets;
pub mod collide;
pub mod compile;
pub mod fixed;
pub mod guns;
pub mod policy;
pub mod session;
pub mod view;

pub use session::PlaySession;
