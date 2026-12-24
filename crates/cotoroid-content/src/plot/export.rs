// SPDX-License-Identifier: GPL-3.0-or-later

//! JSON export of a plot-route graph.
//!
//! The file holds structure only: ids built from resrefs, tags, journal ids
//! and numbers, never text of the game. It is derived from the owner's
//! content, so it is written under `private/logs/` and **never committed**
//! (`AGENTS.md` rule 1).
//!
//! Layout: `nodes` is an array of `{id, kind, attrs, reached}`; an edge is
//! `[from, to, kind, label]` with `from` and `to` indexes into `nodes`. The
//! order is the graph's own numbering and edge order, so the same content
//! gives the same bytes.

use std::io::{self, Write};

use super::analysis::{Analysis, PlotSummary};
use super::model::PlotGraph;

fn s(v: &str) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "\"\"".to_owned())
}

/// Write the graph, the reachability marks and the summary as one JSON
/// object.
///
/// # Errors
///
/// Any error of the writer.
pub fn write_json(
    g: &PlotGraph,
    a: &Analysis,
    summary: &PlotSummary,
    w: &mut dyn Write,
) -> io::Result<()> {
    write!(
        w,
        "{{\"profile\":{},\"fingerprint\":{},\"start\":{{\"modules\":{},\"how\":{}}},",
        s(&g.profile),
        s(&g.fingerprint),
        serde_json::to_string(&a.start.modules).unwrap_or_default(),
        s(&a.start.how)
    )?;
    write!(w, "\"nodes\":[")?;
    for (i, n) in g.node_ids().enumerate() {
        if i > 0 {
            write!(w, ",")?;
        }
        write!(
            w,
            "{{\"id\":{},\"kind\":{},\"reached\":{}",
            s(g.name(n)),
            s(g.kind(n).name()),
            a.reach.is_reached(n)
        )?;
        let attrs = g.attrs(n);
        if !attrs.is_empty() {
            write!(w, ",\"attrs\":{{")?;
            for (j, (k, v)) in attrs.iter().enumerate() {
                if j > 0 {
                    write!(w, ",")?;
                }
                write!(w, "{}:{}", s(k), s(v))?;
            }
            write!(w, "}}")?;
        }
        write!(w, "}}")?;
    }
    write!(w, "],\"edges\":[")?;
    for (i, e) in g.edges.iter().enumerate() {
        if i > 0 {
            write!(w, ",")?;
        }
        write!(
            w,
            "[{},{},{},{}]",
            e.from.0,
            e.to.0,
            s(e.kind.name()),
            s(&e.label)
        )?;
    }
    write!(w, "],\"journal\":[")?;
    for (i, c) in a.categories.iter().enumerate() {
        if i > 0 {
            write!(w, ",")?;
        }
        write!(w, "{{\"tag\":{},\"entries\":[", s(&c.tag))?;
        for (j, e) in c.entries.iter().enumerate() {
            if j > 0 {
                write!(w, ",")?;
            }
            let setters: Vec<String> = e.setters.iter().map(|x| x.0.to_string()).collect();
            write!(
                w,
                "{{\"id\":{},\"end\":{},\"reached\":{},\"setters\":[{}]",
                e.id,
                e.end,
                e.reached,
                setters.join(",")
            )?;
            if let Some(why) = e.why_not {
                write!(w, ",\"why_not\":{}", s(why.name()))?;
            }
            write!(w, "}}")?;
        }
        write!(w, "]}}")?;
    }
    write!(w, "],\"modules\":{{")?;
    for (i, (m, reached)) in a.modules.iter().enumerate() {
        if i > 0 {
            write!(w, ",")?;
        }
        write!(w, "{}:{{\"reached\":{reached}}}", s(m))?;
    }
    write!(w, "}},\"summary\":{}}}", summary.to_json())?;
    writeln!(w)
}
