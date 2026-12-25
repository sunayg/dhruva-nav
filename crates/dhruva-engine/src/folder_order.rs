// SPDX-License-Identifier: GPL-3.0-or-later

//! Chart folder order: the default order, the saved order merged with the
//! folders that exist now, and the effect of a drag. Pure functions, no I/O.

use std::collections::HashSet;
use std::path::PathBuf;

/// What the order needs to know about one chart folder.
#[derive(Debug, Clone)]
pub(crate) struct FolderFacts {
    pub path: PathBuf,
    pub has_overlay_pack: bool,
    pub has_enc: bool,
    pub has_kap: bool,
    pub has_cm93: bool,
    pub best_scale: u32,
}

fn category(f: &FolderFacts) -> u8 {
    if f.has_overlay_pack {
        0
    } else if f.has_enc {
        1
    } else if f.has_kap {
        2
    } else if f.has_cm93 {
        4
    } else {
        3
    }
}

/// Overlay packs, then folders with an ENC, then those with a KAP, then
/// other packs, then CM93-only.
/// Within each, smallest `best_scale` first, ties by path.
pub(crate) fn default_order(folders: &[FolderFacts]) -> Vec<PathBuf> {
    let mut v: Vec<&FolderFacts> = folders.iter().collect();
    v.sort_by(|a, b| {
        (category(a), a.best_scale, &a.path).cmp(&(category(b), b.best_scale, &b.path))
    });
    v.into_iter().map(|f| f.path.clone()).collect()
}

/// The saved paths that are folders now, in saved order (first of a
/// duplicate wins). Other folders go, in default order, just before the first
/// placed folder that follows them in the default order, or at the end.
pub(crate) fn effective_order(saved: &[PathBuf], folders: &[FolderFacts]) -> Vec<PathBuf> {
    let default = default_order(folders);
    let known: HashSet<&PathBuf> = default.iter().collect();
    let mut seen: HashSet<&PathBuf> = HashSet::new();
    let mut result: Vec<PathBuf> = Vec::new();
    for p in saved {
        if known.contains(p) && seen.insert(p) {
            result.push(p.clone());
        }
    }
    let placed: HashSet<PathBuf> = result.iter().cloned().collect();
    for (i, n) in default.iter().enumerate() {
        if placed.contains(n) {
            continue;
        }
        let anchor = default[i + 1..].iter().find(|p| placed.contains(*p));
        match anchor.and_then(|a| result.iter().position(|r| r == a)) {
            Some(pos) => result.insert(pos, n.clone()),
            None => result.push(n.clone()),
        }
    }
    result
}

/// The new saved list after a drag. Starts from `effective` plus the saved
/// paths missing now, each at its saved index. The folders in `moved` take,
/// in `moved`'s sequence, the positions they held. Nothing else moves.
pub(crate) fn merge_moved(
    saved: &[PathBuf],
    effective: &[PathBuf],
    moved: &[PathBuf],
) -> Vec<PathBuf> {
    let mut base: Vec<PathBuf> = effective.to_vec();
    let in_effective: HashSet<&PathBuf> = effective.iter().collect();
    let mut seen: HashSet<&PathBuf> = HashSet::new();
    for (i, p) in saved.iter().enumerate() {
        if !in_effective.contains(p) && seen.insert(p) {
            base.insert(i.min(base.len()), p.clone());
        }
    }
    let mut moved_seen: HashSet<&PathBuf> = HashSet::new();
    let moved: Vec<&PathBuf> = moved
        .iter()
        .filter(|p| in_effective.contains(p) && moved_seen.insert(p))
        .collect();
    let slots: Vec<usize> = base
        .iter()
        .enumerate()
        .filter(|(_, p)| moved_seen.contains(p))
        .map(|(i, _)| i)
        .collect();
    for (slot, p) in slots.into_iter().zip(moved) {
        base[slot] = p.clone();
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }
    fn ps(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(|s| p(s)).collect()
    }
    /// `official` here means a KAP (`kap`) folder; `enc` is separate.
    fn f(path: &str, overlay: bool, official: bool, cm93: bool, scale: u32) -> FolderFacts {
        FolderFacts {
            path: p(path),
            has_overlay_pack: overlay,
            has_enc: false,
            has_kap: official,
            has_cm93: cm93,
            best_scale: scale,
        }
    }
    fn plain(path: &str, scale: u32) -> FolderFacts {
        f(path, false, false, false, scale)
    }

    #[test]
    fn default_order_kinds_then_detail() {
        let folders = vec![
            f("cm", false, false, true, 1),
            plain("pack_b", 50_000),
            f("kap_coarse", false, true, false, 500_000),
            f("overlay", true, false, false, 900_000),
            f("kap_fine", false, true, false, 20_000),
            plain("pack_a", 50_000),
            f("kap_tie", false, true, false, 500_000),
            f("cm_and_kap", false, true, true, 90_000),
        ];
        assert_eq!(
            default_order(&folders),
            ps(&[
                "overlay",
                "kap_fine",
                "cm_and_kap",
                "kap_coarse",
                "kap_tie",
                "pack_a",
                "pack_b",
                "cm"
            ])
        );
    }

    #[test]
    fn default_order_enc_before_kap_even_if_coarser() {
        let mut enc = plain("enc", 500_000);
        enc.has_enc = true;
        let kap = f("kap", false, true, false, 20_000);
        assert_eq!(default_order(&[kap, enc]), ps(&["enc", "kap"]));
    }

    #[test]
    fn effective_order_follows_saved() {
        let folders = vec![plain("a", 1), plain("b", 2), plain("c", 3)];
        let saved = ps(&["c", "a", "b"]);
        assert_eq!(effective_order(&saved, &folders), ps(&["c", "a", "b"]));
    }

    #[test]
    fn effective_order_duplicates_count_once() {
        let folders = vec![plain("a", 1), plain("b", 2)];
        let saved = ps(&["b", "a", "b"]);
        assert_eq!(effective_order(&saved, &folders), ps(&["b", "a"]));
    }

    #[test]
    fn effective_order_skips_missing_folder() {
        let folders = vec![plain("a", 1), plain("b", 2)];
        let saved = ps(&["b", "gone", "a"]);
        assert_eq!(effective_order(&saved, &folders), ps(&["b", "a"]));
    }

    #[test]
    fn effective_order_places_new_folder_at_default() {
        // Default order is a, n, b, c. Saved is c, a, b, so n goes before b.
        let folders = vec![plain("a", 1), plain("n", 2), plain("b", 3), plain("c", 4)];
        let saved = ps(&["c", "a", "b"]);
        assert_eq!(effective_order(&saved, &folders), ps(&["c", "a", "n", "b"]));
        // A new folder with nothing placed after it goes to the end.
        let folders = vec![plain("a", 1), plain("b", 2), plain("z", 9)];
        let saved = ps(&["b", "a"]);
        assert_eq!(effective_order(&saved, &folders), ps(&["b", "a", "z"]));
    }

    #[test]
    fn effective_order_empty_saved_is_default() {
        let folders = vec![plain("b", 2), f("k", false, true, false, 9), plain("a", 1)];
        assert_eq!(effective_order(&[], &folders), default_order(&folders));
        assert!(effective_order(&[], &[]).is_empty());
    }

    #[test]
    fn merge_moved_keeps_unlisted_in_place() {
        let effective = ps(&["A", "X", "B", "C"]);
        let saved = effective.clone();
        let moved = ps(&["C", "A", "B"]);
        assert_eq!(
            merge_moved(&saved, &effective, &moved),
            ps(&["C", "X", "A", "B"])
        );
    }

    #[test]
    fn merge_moved_keeps_missing_folder_slot() {
        let saved = ps(&["A", "M", "B"]);
        let effective = ps(&["A", "B"]);
        let moved = ps(&["B", "A"]);
        assert_eq!(
            merge_moved(&saved, &effective, &moved),
            ps(&["B", "M", "A"])
        );
    }

    #[test]
    fn merge_moved_ignores_unknown_and_keeps_every_folder_once() {
        let saved = ps(&["A", "B"]);
        let effective = ps(&["A", "B"]);
        let out = merge_moved(&saved, &effective, &ps(&["B", "zzz", "B"]));
        assert_eq!(out, ps(&["A", "B"]));
        assert_eq!(merge_moved(&saved, &effective, &[]), ps(&["A", "B"]));
    }
}
