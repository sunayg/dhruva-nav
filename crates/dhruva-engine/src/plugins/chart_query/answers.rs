// SPDX-License-Identifier: GPL-3.0-or-later

//! Finished safety masks, kept so the same question is not worked out
//! again (see "How" in the module above).

use super::{MASK_CACHE_BYTES, MASK_CACHE_ENTRIES};
use dhruva_plugin_protocol::{ChartOptions, MaskArea, SafetyGrid};
use std::collections::{BTreeMap, HashMap};
use std::mem::size_of;

/// One question: the exact bits of the area's four edges, the cell size,
/// the least depth and the clearance. No tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MaskKey([u64; 7]);

impl MaskKey {
    pub(super) fn new(area: &MaskArea, cell_deg: f64, options: &ChartOptions) -> MaskKey {
        MaskKey(
            [
                area.south_deg,
                area.west_deg,
                area.north_deg,
                area.east_deg,
                cell_deg,
                options.min_depth_m,
                options.clearance_m,
            ]
            .map(f64::to_bits),
        )
    }
}

struct Kept {
    grid: SafetyGrid,
    used: u64,
}

/// What one answer takes besides its cells: the key is held twice.
const OVERHEAD: usize = 2 * size_of::<MaskKey>() + size_of::<Kept>() + size_of::<u64>();

/// The answers of one chart generation, the least recently used going
/// first.
#[derive(Default)]
pub(super) struct MaskCache {
    generation: u64,
    map: HashMap<MaskKey, Kept>,
    /// The key of each answer by when it was last used.
    by_use: BTreeMap<u64, MaskKey>,
    bytes: usize,
    tick: u64,
}

impl MaskCache {
    /// Answers of another chart generation are all dropped.
    fn turn_to(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.map.clear();
            self.by_use.clear();
            self.bytes = 0;
        }
    }

    pub(super) fn get(&mut self, key: &MaskKey, generation: u64) -> Option<SafetyGrid> {
        self.turn_to(generation);
        let kept = self.map.get_mut(key)?;
        self.tick += 1;
        self.by_use.remove(&kept.used);
        kept.used = self.tick;
        self.by_use.insert(self.tick, *key);
        Some(kept.grid.clone())
    }

    pub(super) fn put(&mut self, key: MaskKey, generation: u64, grid: &SafetyGrid) {
        self.turn_to(generation);
        let bytes = grid.cells.len() + OVERHEAD;
        // One answer must not push out most of the others.
        if bytes > MASK_CACHE_BYTES / 4 {
            return;
        }
        self.tick += 1;
        let kept = Kept {
            grid: grid.clone(),
            used: self.tick,
        };
        if let Some(old) = self.map.insert(key, kept) {
            self.by_use.remove(&old.used);
            self.bytes -= old.grid.cells.len() + OVERHEAD;
        }
        self.by_use.insert(self.tick, key);
        self.bytes += bytes;
        // The one just put is the newest and within the caps: it stays.
        while self.bytes > MASK_CACHE_BYTES || self.map.len() > MASK_CACHE_ENTRIES {
            let Some((_, oldest)) = self.by_use.pop_first() else {
                break;
            };
            if let Some(old) = self.map.remove(&oldest) {
                self.bytes -= old.grid.cells.len() + OVERHEAD;
            }
        }
    }

    pub(super) fn len(&self) -> usize {
        self.map.len()
    }

    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of `bytes` bytes of cells, and its key.
    fn answer(n: u32, bytes: usize) -> (MaskKey, SafetyGrid) {
        let area = MaskArea {
            south_deg: f64::from(n),
            west_deg: 0.0,
            north_deg: f64::from(n) + 1.0,
            east_deg: 1.0,
        };
        let options = ChartOptions {
            min_depth_m: 0.0,
            clearance_m: 0.0,
        };
        let grid = SafetyGrid {
            area,
            cell_deg: 1.0,
            columns: 1,
            rows: 1,
            cells: vec![0; bytes],
        };
        (MaskKey::new(&area, 1.0, &options), grid)
    }

    #[test]
    fn the_bytes_are_bounded_and_the_least_used_goes() {
        let mut c = MaskCache::default();
        let size = MASK_CACHE_BYTES / 4 - OVERHEAD;
        for n in 0..4 {
            let (k, g) = answer(n, size);
            c.put(k, 1, &g);
        }
        assert_eq!((c.len(), c.bytes()), (4, MASK_CACHE_BYTES));
        // The first is used again, so the second is the least used.
        assert!(c.get(&answer(0, 0).0, 1).is_some());
        let (k, g) = answer(4, 1);
        c.put(k, 1, &g);
        assert!(c.bytes() <= MASK_CACHE_BYTES);
        assert_eq!(c.len(), 4);
        assert!(c.get(&answer(1, 0).0, 1).is_none());
        for n in [0, 2, 3, 4] {
            assert!(c.get(&answer(n, 0).0, 1).is_some(), "{n}");
        }
    }

    #[test]
    fn an_answer_over_a_quarter_is_not_kept() {
        let mut c = MaskCache::default();
        let (k, g) = answer(0, 10);
        c.put(k, 1, &g);
        let held = c.bytes();
        let (k, g) = answer(1, MASK_CACHE_BYTES / 4 - OVERHEAD + 1);
        c.put(k, 1, &g);
        assert_eq!((c.len(), c.bytes()), (1, held));
        assert!(c.get(&k, 1).is_none());
    }

    #[test]
    fn the_same_key_twice_is_counted_once() {
        let mut c = MaskCache::default();
        let (k, g) = answer(0, 100);
        c.put(k, 1, &g);
        c.put(k, 1, &g);
        assert_eq!((c.len(), c.bytes()), (1, 100 + OVERHEAD));
        assert_eq!(c.by_use.len(), 1);
    }

    #[test]
    fn another_generation_empties_it() {
        let mut c = MaskCache::default();
        let (k, g) = answer(0, 10);
        c.put(k, 1, &g);
        assert!(c.get(&k, 2).is_none());
        assert_eq!((c.len(), c.bytes()), (0, 0));
        assert!(c.get(&k, 1).is_none(), "gone, not hidden");
        c.put(k, 1, &g);
        let (k2, g2) = answer(1, 10);
        c.put(k2, 2, &g2);
        assert_eq!(c.len(), 1);
    }
}
