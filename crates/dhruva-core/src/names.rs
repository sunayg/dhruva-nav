// SPDX-License-Identifier: GPL-3.0-or-later

//! Name rules shared by chart import and chart download: the work-folder
//! prefixes in the Charts folder and which path names are safe to create.

/// Prefix of an import staging folder (cleaned at start).
pub const STAGING_PREFIX: &str = ".importing-";
/// Prefix of a paused download job (never cleaned at start).
pub const DOWNLOAD_PREFIX: &str = ".download-";
/// Prefix of an old edition kept during a swap (recovered at start).
pub const REPLACED_PREFIX: &str = ".replaced-";
/// Name of the record an import leaves in its folder.
pub const RECORD_NAME: &str = ".dhruva-import";

/// One of our own names: the record or a work folder.
fn is_own(p: &str) -> bool {
    p == RECORD_NAME || is_work_dir(p)
}

/// True for a work folder: staging, paused download or replaced edition.
/// The catalog and the library list skip these.
pub fn is_work_dir(name: &str) -> bool {
    [STAGING_PREFIX, DOWNLOAD_PREFIX, REPLACED_PREFIX]
        .iter()
        .any(|p| name.starts_with(p))
}

/// A path part that is safe to use: not empty, not `.` or `..`, no `/`,
/// `\` or NUL, at most 255 bytes. `\` is harmless on Linux and Android but
/// is a folder separator elsewhere, so it is never part of a name.
pub fn part_safe(p: &str) -> bool {
    !p.is_empty() && p.len() <= 255 && p != "." && p != ".." && !p.contains(['/', '\\', '\0'])
}

/// A part safe to use for a folder we make: also not one of our own names.
pub fn part_ok(p: &str) -> bool {
    part_safe(p) && !is_own(p)
}

/// Every part of a relative path is safe to use (own names allowed: those
/// files are skipped, not refused).
pub fn rel_ok(rel: &str) -> bool {
    rel.split('/').all(part_safe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_ok_rules() {
        assert!(rel_ok("a/b.kap"));
        assert!(!rel_ok("../x"));
        assert!(!rel_ok("/abs"));
        assert!(!rel_ok("a//b"));
        assert!(!rel_ok("a/./b"));
        assert!(!rel_ok(""));
        assert!(!rel_ok("a\\b.kap"));
        assert!(!part_safe("\\"));
    }

    #[test]
    fn own_names_are_not_ok_for_folders() {
        assert!(part_ok("NOAA"));
        assert!(!part_ok(".importing-1"));
        assert!(!part_ok(".download-1"));
        assert!(!part_ok(".replaced-1"));
        assert!(!part_ok(RECORD_NAME));
        assert!(part_safe(".download-1"));
    }

    #[test]
    fn work_dirs() {
        assert!(is_work_dir(".download-x"));
        assert!(is_work_dir(".replaced-x"));
        assert!(is_work_dir(".importing-x"));
        assert!(!is_work_dir("download-x"));
        assert!(!is_work_dir(RECORD_NAME));
    }
}
