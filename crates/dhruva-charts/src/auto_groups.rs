// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic chart groups: one per chart folder.
//!
//! The engine rebuilds these on each scan. Nothing here touches the file
//! system: paths are compared by components, as `quilt::in_group` does.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::quilt::{ChartGroup, GroupElement};
use crate::source::{ChartInfo, ChartKind};

/// Prefix of every automatic group's id.
pub const AUTO_PREFIX: &str = "auto:";

/// Most subfolders (with charts) that still get a group each. A folder with
/// more (an ENC set with a folder per cell) gets only its own group.
const MAX_SUBFOLDERS: usize = 10;

/// Drops `.` and trailing slashes; never touches the file system.
fn normalise(p: &Path) -> PathBuf {
    p.components().collect()
}

pub fn auto_group_id(folder: &Path) -> String {
    format!("{AUTO_PREFIX}{}", normalise(folder).to_string_lossy())
}

pub fn auto_group_folder(id: &str) -> Option<PathBuf> {
    id.strip_prefix(AUTO_PREFIX).map(PathBuf::from)
}

pub fn is_auto(id: &str) -> bool {
    id.starts_with(AUTO_PREFIX)
}

/// One group per chart folder in `dirs`, then one per subfolder of it.
///
/// A folder with no chart under it gives nothing. Base maps do not count.
/// Order: each folder, then its subfolders by name, following `dirs`.
pub fn auto_groups(dirs: &[PathBuf], charts: &[&ChartInfo]) -> Vec<ChartGroup> {
    let folders = chart_folders(dirs, charts);
    let names = unique_names(&folders);
    folders
        .into_iter()
        .zip(names)
        .map(|(folder, name)| ChartGroup {
            id: auto_group_id(&folder),
            name,
            elements: vec![GroupElement {
                path: folder,
                excluded: Vec::new(),
            }],
        })
        .collect()
}

/// The folders [`auto_groups`] makes a group of, in its order: each folder
/// of `dirs` with a chart under it, then its subfolders with charts (when
/// there are at most ten). Base maps do not count.
pub fn chart_folders(dirs: &[PathBuf], charts: &[&ChartInfo]) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut push = |p: PathBuf, folders: &mut Vec<PathBuf>| {
        if seen.insert(p.clone()) {
            folders.push(p);
        }
    };

    let mut done_dirs: HashSet<PathBuf> = HashSet::new();
    for dir in dirs {
        let dir = normalise(dir);
        if !done_dirs.insert(dir.clone()) {
            continue;
        }
        let under: Vec<&Path> = charts
            .iter()
            .filter(|c| c.kind != ChartKind::Basemap)
            .map(|c| c.path.as_path())
            .filter(|p| p.starts_with(&dir))
            .collect();
        if under.is_empty() {
            continue;
        }
        push(dir.clone(), &mut folders);

        // First part below the dir, for charts that sit inside a subfolder.
        let mut parts: Vec<OsString> = Vec::new();
        for p in under {
            let Ok(rest) = p.strip_prefix(&dir) else {
                continue;
            };
            let mut it = rest.components();
            if let (Some(Component::Normal(first)), Some(_)) = (it.next(), it.next()) {
                parts.push(first.to_owned());
            }
        }
        parts.sort();
        parts.dedup();
        if parts.len() <= MAX_SUBFOLDERS {
            for part in parts {
                push(dir.join(part), &mut folders);
            }
        }
    }
    folders
}

/// Last path part of each folder; where names clash, parent parts are
/// prepended (joined with "/") until the clashing names differ. A root has
/// no last part: its name is the whole path.
fn unique_names(folders: &[PathBuf]) -> Vec<String> {
    let parts: Vec<Vec<String>> = folders
        .iter()
        .map(|f| {
            f.components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect()
        })
        .collect();
    let mut depth = vec![1usize; folders.len()];
    let name = |i: usize, depth: &[usize]| -> String {
        let p = &parts[i];
        if p.is_empty() {
            return folders[i].to_string_lossy().into_owned();
        }
        p[p.len().saturating_sub(depth[i])..].join("/")
    };
    loop {
        let current: Vec<String> = (0..folders.len()).map(|i| name(i, &depth)).collect();
        let mut grew = false;
        for i in 0..folders.len() {
            let clashes = (0..folders.len()).any(|j| j != i && current[j] == current[i]);
            if clashes && depth[i] < parts[i].len() {
                depth[i] += 1;
                grew = true;
            }
        }
        if !grew {
            return current;
        }
    }
}
