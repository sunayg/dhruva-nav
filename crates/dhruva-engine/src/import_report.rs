// SPDX-License-Identifier: GPL-3.0-or-later
//! What an import gave: how many charts, and which of its files can't be
//! read. Worked out from the import's own files and the scan that follows
//! it, so problems of files that were there before are not counted.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::chart_problem::{ChartProblem, chart_problem};

/// See [`crate::Engine::import_report`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Charts this import added or changed.
    pub charts: u64,
    /// Imported files that can't be read.
    pub unreadable: u64,
    /// The file name of the first of them.
    pub first_unreadable: Option<String>,
    /// Imported charts their maker has withdrawn.
    pub cancelled: u64,
}

/// The imported files and what they belong to. Names are lower case, as
/// the Charts folder on Android does not tell `A.KAP` from `a.kap`.
#[derive(Default)]
struct Imported {
    /// Paths below the set's folder.
    files: HashSet<String>,
    /// Every folder holding one of them; `""` is the set's folder.
    folders: HashSet<String>,
    /// `folder/stem` of the ENC base cells (`.000`) and of the update
    /// files (`.001` ...).
    cells: HashSet<String>,
    updates: HashSet<String>,
}

/// `rel` as an ENC cell's file: its `folder/stem`, and whether it is the
/// base (`.000`) rather than an update file.
fn cell_file(rel: &str) -> Option<(&str, bool)> {
    let (stem, ext) = rel.rsplit_once('.')?;
    (ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit())).then_some((stem, ext == "000"))
}

/// `path` below `dest`, lower case.
fn below(dest: &Path, path: &Path) -> Option<String> {
    Some(path.strip_prefix(dest).ok()?.to_str()?.to_lowercase())
}

impl Imported {
    fn new<'a>(files: impl IntoIterator<Item = &'a str>) -> Imported {
        let mut out = Imported::default();
        for file in files {
            let rel = file.to_lowercase();
            if let Some((stem, base)) = cell_file(&rel) {
                let set = if base {
                    &mut out.cells
                } else {
                    &mut out.updates
                };
                set.insert(stem.to_owned());
            }
            let mut folder = rel.as_str();
            while let Some((up, _)) = folder.rsplit_once('/') {
                // Its parents are in already.
                if !out.folders.insert(up.to_owned()) {
                    break;
                }
                folder = up;
            }
            out.folders.insert(String::new());
            out.files.insert(rel);
        }
        out
    }

    /// The chart at `rel` is one of this import's.
    fn chart(&self, rel: &str) -> bool {
        self.files.contains(rel)
            || self.folders.contains(rel)
            || cell_file(rel).is_some_and(|(stem, base)| base && self.updates.contains(stem))
    }

    /// The error at `rel`, of kind `kind`, is about this import's files.
    fn error(&self, rel: &str, kind: ChartProblem) -> bool {
        use ChartProblem::*;
        if self.files.contains(rel) {
            return true;
        }
        // A folder that is missing or closed is not a damaged file.
        if matches!(kind, Missing | NoAccess) {
            return false;
        }
        // An update file of an imported cell, even one that is missing.
        self.folders.contains(rel)
            || cell_file(rel).is_some_and(|(stem, base)| !base && self.cells.contains(stem))
    }
}

/// The report of an import of `files` (paths below `dest`), from the paths
/// of the catalog's `charts` and the chart `errors` after the rescan.
pub(crate) fn import_report<'a>(
    dest: &Path,
    files: impl IntoIterator<Item = &'a str>,
    charts: impl IntoIterator<Item = &'a Path>,
    errors: &[(PathBuf, String)],
) -> ImportReport {
    let imported = Imported::new(files);
    let charts = charts
        .into_iter()
        .filter(|c| below(dest, c).is_some_and(|rel| imported.chart(&rel)))
        .count();
    let mut report = ImportReport {
        charts: charts as u64,
        ..ImportReport::default()
    };
    let mut unreadable = HashSet::new();
    let mut cancelled = HashSet::new();
    for (path, message) in errors {
        use ChartProblem::*;
        let kind = chart_problem(message);
        if !below(dest, path).is_some_and(|rel| imported.error(&rel, kind)) {
            continue;
        }
        match kind {
            Unreadable | Unsupported | Other | Missing | NoAccess => {
                if unreadable.insert(path) && report.first_unreadable.is_none() {
                    report.first_unreadable =
                        path.file_name().map(|n| n.to_string_lossy().into_owned());
                }
            }
            Cancelled => {
                cancelled.insert(path);
            }
            PartlyDamaged | UpdateIgnored => {}
        }
    }
    report.unreadable = unreadable.len() as u64;
    report.cancelled = cancelled.len() as u64;
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{MISSING_PREFIX, NO_ACCESS_PREFIX};

    const DEST: &str = "/lib/Set";

    fn p(rel: &str) -> PathBuf {
        if rel.is_empty() {
            PathBuf::from(DEST)
        } else {
            Path::new(DEST).join(rel)
        }
    }

    fn run(files: &[&str], charts: &[PathBuf], errors: &[(PathBuf, &str)]) -> ImportReport {
        let errors: Vec<(PathBuf, String)> = errors
            .iter()
            .map(|(p, m)| (p.clone(), (*m).to_owned()))
            .collect();
        import_report(
            Path::new(DEST),
            files.iter().copied(),
            charts.iter().map(PathBuf::as_path),
            &errors,
        )
    }

    const BAD: &str = "corrupt chart: x";

    #[test]
    fn only_the_imports_own_files_count() {
        let r = run(
            &["a.kap", "sub/b.kap"],
            &[p("a.kap"), p("old.kap"), PathBuf::from("/lib/Other/a.kap")],
            &[
                (p("sub/b.kap"), BAD),
                (p("old-bad.kap"), BAD),
                (PathBuf::from("/lib/Other/sub/b.kap"), BAD),
                (PathBuf::from("/lib/Set (2)/a.kap"), BAD),
            ],
        );
        assert_eq!(r.charts, 1);
        assert_eq!(r.unreadable, 1);
        assert_eq!(r.first_unreadable.as_deref(), Some("b.kap"));
        assert_eq!(r.cancelled, 0);
    }

    #[test]
    fn names_match_without_case() {
        let r = run(
            &["maps/A.KAP", "maps/b.kap"],
            &[p("Maps/a.kap")],
            &[(p("Maps/B.kap"), BAD)],
        );
        assert_eq!((r.charts, r.unreadable), (1, 1));
    }

    #[test]
    fn an_update_file_counts_its_cell() {
        let r = run(
            &["c/X.001"],
            &[p("c/X.000"), p("c/Y.000"), p("d/X.000")],
            &[],
        );
        assert_eq!(r.charts, 1);
    }

    #[test]
    fn a_missing_update_of_an_imported_cell_counts() {
        let r = run(
            &["c/X.000", "c/X.002"],
            &[p("c/X.000")],
            &[(p("c/X.001"), BAD), (p("c/Y.001"), BAD)],
        );
        assert_eq!((r.charts, r.unreadable), (1, 1));
        assert_eq!(r.first_unreadable.as_deref(), Some("X.001"));
    }

    #[test]
    fn a_folder_chart_or_error_holding_an_imported_file_counts() {
        // A CM93 set or base map is its folder.
        let r = run(&["cm93/00300000/A/x.A"], &[p("cm93")], &[]);
        assert_eq!(r.charts, 1);
        let r = run(&["x.dat"], &[p("")], &[]);
        assert_eq!(r.charts, 1);
        let r = run(&["cm93/x.A"], &[p("other")], &[(p("cm93"), BAD)]);
        assert_eq!((r.charts, r.unreadable), (0, 1));
        // Above the set: not this import's.
        let r = run(
            &["a.kap"],
            &[PathBuf::from("/lib")],
            &[(PathBuf::from("/lib"), BAD)],
        );
        assert_eq!((r.charts, r.unreadable), (0, 0));
    }

    #[test]
    fn each_kind_counts_as_it_should() {
        let gone = format!("{MISSING_PREFIX}/x");
        let closed = format!("{NO_ACCESS_PREFIX}/x");
        let r = run(
            &["a", "b", "c", "d", "e", "f", "g", "h"],
            &[],
            &[
                (p("a"), "unsupported: x"),
                (p("b"), "something else"),
                (p("c"), "chart cancelled: x"),
                (p("d"), "chart partly damaged: x"),
                (p("e"), "update file ignored: x"),
                (p("f"), gone.as_str()),
                (p("g"), closed.as_str()),
            ],
        );
        assert_eq!((r.unreadable, r.cancelled), (4, 1));
        assert_eq!(r.first_unreadable.as_deref(), Some("a"));
    }

    #[test]
    fn a_folder_out_of_reach_is_not_a_file_that_cannot_be_read() {
        let gone = format!("{MISSING_PREFIX}/x");
        let r = run(&["a/b.kap"], &[], &[(p("a"), gone.as_str())]);
        assert_eq!(r.unreadable, 0);
    }

    #[test]
    fn a_path_counts_once() {
        let r = run(
            &["a.kap"],
            &[],
            &[
                (p("a.kap"), "chart partly damaged: x"),
                (p("a.kap"), BAD),
                (p("a.kap"), BAD),
            ],
        );
        assert_eq!(r.unreadable, 1);
    }

    #[test]
    fn many_files_are_quick() {
        let files: Vec<String> = (0..50_000)
            .map(|i| format!("d{}/c{i}.kap", i % 100))
            .collect();
        let charts: Vec<PathBuf> = files.iter().map(|f| p(f)).collect();
        let errors: Vec<(PathBuf, String)> =
            charts.iter().map(|c| (c.clone(), BAD.to_owned())).collect();
        let t = std::time::Instant::now();
        let r = import_report(
            Path::new(DEST),
            files.iter().map(String::as_str),
            charts.iter().map(PathBuf::as_path),
            &errors,
        );
        assert_eq!((r.charts, r.unreadable), (50_000, 50_000));
        assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
    }
}
