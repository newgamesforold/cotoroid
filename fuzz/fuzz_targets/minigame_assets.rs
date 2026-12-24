// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target (ADR-0049, piece 3): arbitrary bytes as the area's `MiniGame`
//! struct and as the track and obstacle models. Nothing may panic; a missing
//! or malformed track, hit box or struct is counted.

#![no_main]

use cotoroid_core::minigame::play::assets::{ModelFile, load};
use cotoroid_core::minigame::play::compile::compile;
use cotoroid_core::minigame::{parse, MinigameDecl};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::lyt::Lyt;
use libfuzzer_sys::fuzz_target;
use std::sync::Arc;

fuzz_target!(|data: &[u8]| {
    let decl = Gff::parse(data)
        .ok()
        .and_then(|g| parse(&g.root))
        .unwrap_or_else(|| MinigameDecl {
            player: cotoroid_core::minigame::FollowerDecl {
                name: "t".into(),
                ..Default::default()
            },
            ..MinigameDecl::default()
        });
    let lyt = Lyt::parse(data).map(|(l, _)| l).unwrap_or_default();
    let half = data.len() / 2;
    let (mdl, mdx) = data.split_at(half);
    let assets = load(&decl, &lyt, &mut |_, file| match file {
        ModelFile::Mdl => Some(mdl.to_vec()),
        ModelFile::Mdx => Some(mdx.to_vec()),
    });
    let _ = compile(&decl, &Arc::new(assets));
});
