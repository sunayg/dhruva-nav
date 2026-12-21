// SPDX-License-Identifier: GPL-3.0-or-later

//! S-57 update files (`.001`, `.002`, …) merged into the raw records of a
//! base cell (IHO S-57 Edition 3.1, Part 3, §8; the record rules follow
//! GDAL's `S57Reader::ApplyRecordUpdate`).
//!
//! Each file is applied to a copy of the records and kept only if every
//! record in it applied, so a cell is never left half-updated. The first
//! file that cannot be applied stops the merge: later files build on it.

use crate::S57Error;
use crate::iso8211::{Iso8211, Record};
use crate::raw::{
    Control, FeatureRecord, RCNM_VC, RCNM_VE, RCNM_VF, RCNM_VI, Raw, RecordCounts, VectorRecord,
    read_feature, read_vector,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What an [`UpdateIssue`] means for the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateIssueKind {
    /// An update of the cell's edition could not be applied: the cell is
    /// shown up to the update before it and may be out of date.
    Stale,
    /// A leftover file of another edition, skipped. Harmless.
    Ignored,
    /// An update with EDTN 0: the producer has cancelled the cell (S-57
    /// Part 3, §8). It should not be used.
    Cancelled,
}

/// An update file that could not be applied, was ignored, or cancels the
/// cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UpdateIssue {
    /// File name, e.g. `US5NY1BE.003`.
    pub file: String,
    pub kind: UpdateIssueKind,
    pub message: String,
}

/// The update files of the base cell `base`: files beside it with the same
/// stem in any case (copies may change the case of names) and a 3-digit
/// extension `001`–`999`, sorted by number. Only regular files (through
/// links) and links that lead nowhere are listed.
pub fn update_files(base: &Path) -> Vec<(u32, PathBuf)> {
    let Some(stem) = base.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let dir = match base.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(u32, PathBuf)> = entries
        .flatten()
        // Through links. Not a folder, FIFO, socket or device: reading a
        // FIFO would block. A link that leads nowhere is kept, to be
        // reported as an update that could not be read.
        .filter(|e| std::fs::metadata(e.path()).map_or(true, |m| m.is_file()))
        .filter_map(|e| {
            let path = e.path();
            if !path.file_stem()?.to_str()?.eq_ignore_ascii_case(stem) {
                return None;
            }
            let ext = path.extension()?.to_str()?;
            if ext.len() != 3 || !ext.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let n: u32 = ext.parse().ok()?;
            (n >= 1).then_some((n, path))
        })
        .collect();
    out.sort();
    out
}

/// Merge the update files of `base` into `raw`, in order from the one after
/// the base's own update number. Returns what could not be applied.
///
/// A file of another edition is named and ignored, whatever its number, so
/// an old edition's updates beside a new edition raise no gap. A file with
/// edition 0 cancels the cell: it is named and nothing after it is read.
/// A file whose DSID names another cell is refused, as a failed update:
/// its edition says nothing about this cell.
pub(crate) fn apply_updates(raw: &mut Raw, base: &Path) -> Vec<UpdateIssue> {
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // The cell's own name (DSNM without extension), else its file's.
    let cell_name = raw.name.clone().unwrap_or_else(|| stem.clone());
    let mut issues = Vec::new();
    let mut expected = raw.update.saturating_add(1);
    for (n, path) in update_files(base) {
        // At or below the base's UPDN: already in a re-issued base.
        if n < expected {
            continue;
        }
        let file = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stale = |reason: &str, applied: u32| {
            format!("{reason}; chart shown up to update {applied} and may be out of date")
        };
        // A file that cannot be read counts as this edition's.
        let update = UpdateFile::read(&path);
        let own = |u: &UpdateFile| {
            u.head
                .name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&cell_name))
        };
        if let Ok(u) = &update
            && own(u)
            && u.head.edition == 0
        {
            issues.push(UpdateIssue {
                file,
                kind: UpdateIssueKind::Cancelled,
                message: "edition 0: the chart is cancelled by its producer and should \
                          not be used"
                    .into(),
            });
            break;
        }
        if let Ok(u) = &update
            && own(u)
            && u.head.edition != raw.edition
        {
            issues.push(UpdateIssue {
                file,
                kind: UpdateIssueKind::Ignored,
                message: format!(
                    "belongs to edition {}, not edition {}; ignored",
                    u.head.edition, raw.edition
                ),
            });
            continue;
        }
        if n > expected {
            issues.push(UpdateIssue {
                file: format!("{stem}.{expected:03}"),
                kind: UpdateIssueKind::Stale,
                message: stale(&format!("update {expected} is missing"), raw.update),
            });
            break;
        }
        let checked = update.and_then(|u| match (own(&u), u.head.update) {
            (false, _) => Err(format!(
                "is an update of cell {}, not of {cell_name}",
                u.head.name.as_deref().unwrap_or("?")
            )),
            (true, m) if m == n => Ok(u),
            (true, m) => Err(format!("says in its DSID that it is update {m}")),
        });
        match checked.and_then(|u| u.apply(raw)) {
            Ok(next) => {
                *raw = next;
                raw.update = n;
                expected = n.saturating_add(1);
            }
            Err(reason) => {
                issues.push(UpdateIssue {
                    file,
                    kind: UpdateIssueKind::Stale,
                    message: stale(&reason, raw.update),
                });
                break;
            }
        }
    }
    issues
}

/// An update file, parsed.
struct UpdateFile {
    iso: Iso8211,
    records: Vec<Record>,
    /// Its dataset fields (DSID, DSSI).
    head: Raw,
}

fn error_text(e: S57Error) -> String {
    e.to_string()
}

impl UpdateFile {
    fn read(path: &Path) -> Result<UpdateFile, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot be read: {e}"))?;
        let (iso, records) = Iso8211::open(&bytes).map_err(error_text)?;
        let head = Raw::read_header(&iso, &records).map_err(error_text)?;
        if head.name.is_none() {
            return Err("not an S-57 update file: no DSID".into());
        }
        Ok(UpdateFile { iso, records, head })
    }

    /// `raw` with every record of this file applied.
    fn apply(self, raw: &Raw) -> Result<Raw, String> {
        let nall = if self.head.nall == 0 {
            raw.nall
        } else {
            self.head.nall
        };
        let mut next = raw.clone();
        let mut found = RecordCounts::default();
        for rec in &self.records {
            if rec.fields.iter().any(|f| f.tag == "VRID") {
                let r = read_vector(&self.iso, rec).map_err(error_text)?;
                if let Some(i) = VECTOR_TYPES.iter().position(|&t| t == r.key.0) {
                    found.vectors[i] += 1;
                }
                apply_vector(&mut next, r)?;
            } else if rec.fields.iter().any(|f| f.tag == "FRID") {
                let r = read_feature(&self.iso, rec, nall).map_err(error_text)?;
                found.features += 1;
                apply_feature(&mut next, r)?;
            }
        }
        if let Some(listed) = self.head.counts {
            check_counts(&listed, &found)?;
        }
        if !self.head.issue_date.is_empty() {
            next.issue_date = self.head.issue_date;
        }
        Ok(next)
    }
}

/// Vector record types in the order of [`RecordCounts::vectors`].
const VECTOR_TYPES: [u8; 4] = [RCNM_VI, RCNM_VC, RCNM_VE, RCNM_VF];

/// The records found in an update file must be the ones its DSSI lists.
/// A file cut short between two records still parses; only its counts
/// show that records are missing. (GDAL does not check this; the update
/// files of real NOAA cells match their counts.)
fn check_counts(listed: &RecordCounts, found: &RecordCounts) -> Result<(), String> {
    let names = ["isolated node", "connected node", "edge", "face"];
    let pairs = std::iter::once(("feature", listed.features, found.features)).chain(
        names
            .iter()
            .zip(listed.vectors.iter().zip(found.vectors))
            .map(|(name, (&l, f))| (*name, l, f)),
    );
    for (what, listed, found) in pairs {
        if listed != found {
            return Err(format!(
                "its DSSI lists {listed} {what} records but it holds {found}; \
                 the file is cut short or damaged"
            ));
        }
    }
    Ok(())
}

fn vector_name((rcnm, rcid): (u8, u32)) -> String {
    match rcnm {
        RCNM_VI => format!("isolated node {rcid}"),
        RCNM_VC => format!("connected node {rcid}"),
        RCNM_VE => format!("edge {rcid}"),
        RCNM_VF => format!("face {rcid}"),
        _ => format!("vector record {rcnm}/{rcid}"),
    }
}

/// A modify or delete must carry the record's next version.
fn check_version(what: &str, old: u16, new: u16) -> Result<(), String> {
    if u32::from(old) + 1 == u32::from(new) {
        Ok(())
    } else {
        Err(format!(
            "{what} is at version {old}, but the update is version {new}"
        ))
    }
}

fn apply_vector(raw: &mut Raw, r: VectorRecord) -> Result<(), String> {
    let what = vector_name(r.key);
    if !matches!(r.key.0, RCNM_VI | RCNM_VC | RCNM_VE | RCNM_VF) {
        return Err(format!("{what} has an unknown record type"));
    }
    let missing = || format!("{what} is not in the chart");
    match r.ruin {
        1 => {
            if raw.vectors.contains_key(&r.key) {
                return Err(format!("{what} is inserted but already exists"));
            }
            raw.vectors.insert(r.key, r.vector);
        }
        2 => {
            let old = raw.vectors.get(&r.key).ok_or_else(missing)?;
            check_version(&what, old.rver, r.vector.rver)?;
            raw.vectors.remove(&r.key);
        }
        3 => {
            let old = raw.vectors.get_mut(&r.key).ok_or_else(missing)?;
            check_version(&what, old.rver, r.vector.rver)?;
            old.rver = r.vector.rver;
            let new = r.vector;
            if let Some(c) = r.vrpc {
                edit(&mut old.pointers, c, &new.pointers, &what, "VRPT")?;
            }
            // Soundings keep their coordinates in SG3D: the update's SG3D
            // rows, or (for a delete, which has no rows) a target with
            // SG3D and no SG2D.
            let soundings = !new.sg3d.is_empty()
                || (new.sg2d.is_empty() && old.sg2d.is_empty() && !old.sg3d.is_empty());
            match (r.sgcc, soundings) {
                (Some(c), true) => edit(&mut old.sg3d, c, &new.sg3d, &what, "SG3D")?,
                (Some(c), false) => edit(&mut old.sg2d, c, &new.sg2d, &what, "SG2D")?,
                // Coordinates without SGCC replace them all (as GDAL does
                // for SG2D, GDAL issue 5306), so none are silently lost.
                (None, _) => {
                    if !new.sg2d.is_empty() {
                        old.sg2d = new.sg2d;
                    }
                    if !new.sg3d.is_empty() {
                        old.sg3d = new.sg3d;
                    }
                }
            }
            set_attributes(&mut old.attrs, &new.attrs);
        }
        ruin => return Err(format!("{what} has an unknown update instruction {ruin}")),
    }
    Ok(())
}

fn apply_feature(raw: &mut Raw, r: FeatureRecord) -> Result<(), String> {
    let rcid = r.feature.rcid;
    let what = format!("feature {rcid}");
    let found = raw
        .feature_index
        .get(&rcid)
        .copied()
        .filter(|&i| raw.features.get(i).is_some_and(Option::is_some));
    let missing = || format!("{what} is not in the chart");
    match r.ruin {
        1 => {
            if found.is_some() {
                return Err(format!("{what} is inserted but already exists"));
            }
            raw.feature_index.insert(rcid, raw.features.len());
            raw.features.push(Some(r.feature));
        }
        2 => {
            let i = found.ok_or_else(missing)?;
            let old = raw.features[i].as_ref().ok_or_else(missing)?;
            check_version(&what, old.rver, r.feature.rver)?;
            raw.features[i] = None;
            raw.feature_index.remove(&rcid);
        }
        3 => {
            let i = found.ok_or_else(missing)?;
            let old = raw.features[i].as_mut().ok_or_else(missing)?;
            check_version(&what, old.rver, r.feature.rver)?;
            old.rver = r.feature.rver;
            if let Some(c) = r.fspc {
                edit(&mut old.pointers, c, &r.feature.pointers, &what, "FSPT")?;
            }
            // FFPC/FFPT (links between features) are not read.
            set_attributes(&mut old.attrs, &r.feature.attrs);
        }
        ruin => return Err(format!("{what} has an unknown update instruction {ruin}")),
    }
    Ok(())
}

/// Apply a control field to `list` with the update's `rows`: insert
/// `count` rows before row `index` (1-based; one past the end appends),
/// delete `count` rows from `index`, or replace `count` rows from `index`.
fn edit<T: Clone>(
    list: &mut Vec<T>,
    c: Control,
    rows: &[T],
    what: &str,
    field: &str,
) -> Result<(), String> {
    let bad = || {
        format!(
            "{what}: {field} update (instruction {}, row {}, count {}) does not fit its {} rows",
            c.instruction,
            c.index,
            c.count,
            list.len()
        )
    };
    let start = c.index.checked_sub(1).ok_or_else(bad)?;
    let end = start.checked_add(c.count).ok_or_else(bad)?;
    let given = rows.get(..c.count);
    match c.instruction {
        1 => {
            let (true, Some(new)) = (start <= list.len(), given) else {
                return Err(bad());
            };
            list.splice(start..start, new.iter().cloned());
        }
        2 => {
            if end > list.len() {
                return Err(bad());
            }
            list.drain(start..end);
        }
        3 => {
            let (true, Some(new)) = (end <= list.len(), given) else {
                return Err(bad());
            };
            list[start..end].clone_from_slice(new);
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// Set each attribute of `rows` in `attrs`; a value starting with the
/// delete marker 0x7F removes the attribute (if it is there).
fn set_attributes(attrs: &mut Vec<(u16, String)>, rows: &[(u16, String)]) {
    for (code, value) in rows {
        let at = attrs.iter().rposition(|(c, _)| c == code);
        match (value.starts_with('\u{7f}'), at) {
            (true, Some(i)) => {
                attrs.remove(i);
            }
            (true, None) => {}
            (false, Some(i)) => attrs[i].1.clone_from(value),
            (false, None) => attrs.push((*code, value.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(instruction: u8, index: usize, count: usize) -> Control {
        Control {
            instruction,
            index,
            count,
        }
    }

    fn edited(ctl: Control, rows: &[u8]) -> Result<Vec<u8>, String> {
        let mut list = vec![1, 2, 3];
        edit(&mut list, ctl, rows, "edge 1", "VRPT").map(|()| list)
    }

    #[test]
    fn edit_inserts_before_index() {
        assert_eq!(edited(c(1, 1, 2), &[8, 9]), Ok(vec![8, 9, 1, 2, 3]));
        assert_eq!(edited(c(1, 3, 1), &[8]), Ok(vec![1, 2, 8, 3]));
        // One past the end appends.
        assert_eq!(edited(c(1, 4, 1), &[8]), Ok(vec![1, 2, 3, 8]));
    }

    #[test]
    fn edit_deletes_and_replaces_from_index() {
        assert_eq!(edited(c(2, 2, 2), &[]), Ok(vec![1]));
        assert_eq!(edited(c(3, 2, 2), &[8, 9]), Ok(vec![1, 8, 9]));
    }

    #[test]
    fn edit_out_of_range_is_an_error_not_a_panic() {
        for ctl in [
            c(1, 0, 1),
            c(1, 5, 1),
            c(1, 1, 3),
            c(2, 0, 1),
            c(2, 3, 2),
            c(2, usize::MAX, 2),
            c(3, 3, 2),
            c(3, 1, 2),
            c(4, 1, 1),
        ] {
            let err = edited(ctl, &[8]).unwrap_err();
            assert!(err.starts_with("edge 1: VRPT update"), "{err}");
        }
    }

    #[test]
    fn set_attributes_sets_adds_and_deletes() {
        let mut attrs = vec![(75, "3".to_string()), (116, "A".to_string())];
        let rows = [
            (75, "4".to_string()),
            (116, "\u{7f}".to_string()),
            (301, "Bouée".to_string()),
            (999, "\u{7f}".to_string()),
        ];
        set_attributes(&mut attrs, &rows);
        assert_eq!(
            attrs,
            vec![(75, "4".to_string()), (301, "Bouée".to_string())]
        );
    }
}
