// SPDX-License-Identifier: GPL-3.0-or-later

//! What goes off when the saved folder order, chart groups and hidden
//! charts are cleared, and which new files start off. Pure functions, no
//! I/O.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dhruva_charts::quilt::{ChartGroup, in_group};
use dhruva_charts::{ChartInfo, ChartKind};

/// Something to tell the person once after their old chart settings were
/// cleared: see `Engine::take_chart_notice`. Said in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChartNotice {
    /// A saved folder order was cleared.
    OrderCleared,
    /// A picked chart group is gone; the charts outside it were switched
    /// off.
    GroupCleared,
}

pub(crate) struct Tidy {
    /// Every chart and pack that is now switched off, in path order.
    pub off: Vec<PathBuf>,
    pub notices: Vec<ChartNotice>,
}

/// `off`, plus the `hidden` charts, plus every chart and pack of `charts`
/// outside the picked `group`. Base maps are never switched off.
pub(crate) fn tidy(
    charts: &[&ChartInfo],
    off: &HashSet<PathBuf>,
    hidden: &HashSet<PathBuf>,
    group: Option<&ChartGroup>,
    saved_order: &[PathBuf],
) -> Tidy {
    let mut set: HashSet<&PathBuf> = off.iter().chain(hidden).collect();
    if let Some(g) = group {
        set.extend(
            charts
                .iter()
                .filter(|i| i.kind != ChartKind::Basemap && !in_group(&i.path, g))
                .map(|i| &i.path),
        );
    }
    let mut off: Vec<PathBuf> = set.into_iter().cloned().collect();
    off.sort();
    let mut notices = Vec::new();
    if !saved_order.is_empty() {
        notices.push(ChartNotice::OrderCleared);
    }
    if group.is_some() {
        notices.push(ChartNotice::GroupCleared);
    }
    Tidy { off, notices }
}

/// The charts of `new` that were not in `old` nor `seen_on`, and whose
/// folder had charts in `old`, every one of them switched off. A folder
/// with something in `missed` (what the scan of `old` could not read) in
/// or above it does not count: it may hold charts that are on.
/// `folder_of` is asked once for each chart.
pub(crate) fn new_in_off_folders(
    old: &[&ChartInfo],
    new: &[&ChartInfo],
    off: &HashSet<PathBuf>,
    seen_on: &HashSet<PathBuf>,
    missed: &[PathBuf],
    folder_of: impl Fn(&Path) -> PathBuf,
) -> Vec<PathBuf> {
    if off.is_empty() {
        return Vec::new();
    }
    let known: HashSet<&Path> = old.iter().map(|i| i.path.as_path()).collect();
    let fresh: Vec<&&ChartInfo> = new
        .iter()
        .filter(|i| {
            i.kind != ChartKind::Basemap
                && !known.contains(i.path.as_path())
                && !seen_on.contains(&i.path)
        })
        .collect();
    if fresh.is_empty() {
        return Vec::new();
    }
    // Per folder of `old`: whether every chart in it is off.
    let mut all_off: HashMap<PathBuf, bool> = HashMap::new();
    for i in old.iter().filter(|i| i.kind != ChartKind::Basemap) {
        *all_off.entry(folder_of(&i.path)).or_insert(true) &= off.contains(&i.path);
    }
    // A chart of `old` with a warning was still read.
    for p in missed.iter().filter(|p| !known.contains(p.as_path())) {
        for (folder, off) in &mut all_off {
            *off &= !(p.starts_with(folder) || folder.starts_with(p));
        }
    }
    fresh
        .into_iter()
        .filter(|i| all_off.get(&folder_of(&i.path)) == Some(&true))
        .map(|i| i.path.clone())
        .collect()
}
