// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes seed inputs for the `rules_tables` fuzz target: one input per table
//! of the synthetic set (first byte = table index, rest = the binary 2DA).
//!
//! `cargo run -p cotoroid-rules --example gen_seeds -- fuzz/corpus/rules_tables`

use cotoroid_rules::TableSource;
use cotoroid_rules::load::names;
use cotoroid_rules::testing::synthetic_source;

const SUB_TABLES: [&str; 5] = ["t_atk_a", "t_atk_b", "t_st_a", "t_st_b", "t_st_c"];

fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).expect("usage: gen_seeds <dir>");
    std::fs::create_dir_all(&dir)?;
    let source = synthetic_source();
    let all: Vec<&str> = names::ALL.iter().copied().chain(SUB_TABLES).collect();
    for (index, name) in all.iter().enumerate() {
        let fetched = source
            .fetch(name)
            .expect("fetch")
            .expect("synthetic table exists");
        let mut bytes = vec![u8::try_from(index).expect("few tables")];
        bytes.extend(fetched.table.to_binary().expect("serialise"));
        std::fs::write(format!("{dir}/seed_{index:02}_{name}"), bytes)?;
    }
    Ok(())
}
