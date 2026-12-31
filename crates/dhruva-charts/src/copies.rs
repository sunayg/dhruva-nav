// SPDX-License-Identifier: GPL-3.0-or-later

//! The same ENC cell twice (two folders). Only the newest copy that can be
//! used is drawn, tapped or read; the others are left out.
//!
//! Two charts are copies when both are ENCs of one cell name (any case, with
//! or without `.000`) and their bounds intersect. The newest is the one of
//! the greatest [`CellEdition`](crate::source::CellEdition); of equal ones,
//! the one whose path sorts last. A chart whose edition is not known is a
//! copy of nothing.

use crate::source::{ChartKind, ChartSource};
use std::collections::HashMap;
use std::sync::Arc;

/// The groups of `charts` that are copies of one another: indices, newest
/// first. Only groups of two or more.
pub fn copies(charts: &[Arc<dyn ChartSource>]) -> Vec<Vec<usize>> {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in charts.iter().enumerate() {
        let info = c.info();
        if info.kind != ChartKind::Enc {
            continue;
        }
        let mut name = info.name.to_ascii_lowercase();
        if let Some(stem) = name.strip_suffix(".000") {
            name.truncate(stem.len());
        }
        by_name.entry(name).or_default().push(i);
    }
    let mut out = Vec::new();
    for named in by_name.into_values().filter(|v| v.len() > 1) {
        let mut newest: Vec<_> = named
            .into_iter()
            .filter_map(|i| Some((charts[i].cell_edition()?, &charts[i].info().path, i)))
            .collect();
        newest.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        // Each joins the first newer copy it lies over, else starts anew:
        // one name may be used by cells far apart.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (_, _, i) in newest {
            let bounds = &charts[i].info().bounds;
            match groups
                .iter_mut()
                .find(|g| charts[g[0]].info().bounds.intersects(bounds))
            {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
        out.extend(groups.into_iter().filter(|g| g.len() > 1));
    }
    out
}
