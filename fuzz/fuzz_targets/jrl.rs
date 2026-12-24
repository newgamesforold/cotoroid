// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target: arbitrary bytes into the typed JRL view. Validation must not
//! panic and must account for every category; a view that can be written
//! must read back to a view that writes the same bytes.

#![no_main]

use cotoroid_formats::jrl::Jrl;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(jrl) = Jrl::parse(data) else {
        return;
    };
    let v = jrl.validate();
    assert_eq!(v.categories_checked, jrl.categories.len());
    assert!(v.categories_with_end <= v.categories_checked);
    assert!(v.categories_with_unique_ids <= v.categories_checked);
    for c in &jrl.categories {
        if let Some(tag) = c.tag.as_deref() {
            let _ = jrl.category(tag);
            let _ = jrl.category_ignore_case(tag);
        }
    }
    if let Ok(written) = jrl.to_bytes() {
        let again = Jrl::parse(&written).expect("a written JRL must parse");
        assert_eq!(written, again.to_bytes().expect("rewrite"));
    }
});
