// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic conformance and invariant runners.
//!
//! Cross-cutting tests live in `tests/`; reusable checks live here so they can
//! be unit-tested themselves (a check that can never fire proves nothing).

pub mod architecture;
