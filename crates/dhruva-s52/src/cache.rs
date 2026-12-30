// SPDX-License-Identifier: GPL-3.0-or-later

//! A bounded cache of encoded draw lists.

use crate::S52Settings;
use crate::build::sane_px_per_mm;
use dhruva_core::TileId;
use lru::LruCache;
use std::mem::size_of;
use std::sync::Arc;

/// The most bytes a [`DrawListCache`] holds (64 MiB), lists and per-entry
/// overhead together.
pub const DRAW_LIST_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// The most lists a [`DrawListCache`] holds: a second bound, so many
/// small or empty lists ("no vector chart here", cached while panning over
/// raster charts or open water) cannot pile up. 65 536 entries is far more
/// than a screen shows at any zoom, and at most a few MiB of keys.
pub const DRAW_LIST_CACHE_ENTRIES: usize = 65_536;

/// What one entry costs besides its list's bytes: the key, the `Arc`, and
/// a rough allowance for the LRU node and the `Arc`'s heap block.
const ENTRY_OVERHEAD_BYTES: usize = size_of::<CacheKey>() + size_of::<Arc<Vec<u8>>>() + 64;

/// What a draw list depends on: the tile, the S-52 settings, the pixel
/// density and the generation of the chart set (the caller bumps it when
/// cells are added, removed or re-prepared).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub tile: TileId,
    pub settings_hash: u64,
    /// The density the builder draws at: `px_per_mm` made sane as it does
    /// (a bad value becomes the app's; kept within 0.5..=50), so values
    /// drawn alike share one entry.
    pub px_per_mm_bits: u32,
    pub generation: u64,
    /// The draw band the list is for; [`CacheKey::ALL_BANDS`] for every ENC.
    pub band: u32,
}

impl CacheKey {
    /// `band` of a list that holds all the ENCs (no band).
    pub const ALL_BANDS: u32 = u32::MAX;

    /// The same key for draw band `band`.
    pub fn with_band(mut self, band: u32) -> Self {
        self.band = band;
        self
    }

    pub fn new(tile: TileId, settings: &S52Settings, px_per_mm: f32, generation: u64) -> Self {
        CacheKey {
            tile,
            settings_hash: settings_hash(settings),
            px_per_mm_bits: (sane_px_per_mm(px_per_mm) as f32).to_bits(),
            generation,
            band: Self::ALL_BANDS,
        }
    }
}

/// FNV-1a over the settings' fields: stable across runs and Rust versions.
pub fn settings_hash(s: &S52Settings) -> u64 {
    let mut bytes = Vec::with_capacity(29);
    for v in [s.shallow_m, s.safety_m, s.deep_m] {
        bytes.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    bytes.push(s.category as u8);
    bytes.push(u8::from(s.text));
    bytes.push(u8::from(s.show_names));
    bytes.push(u8::from(s.show_light_descriptions));
    bytes.push(u8::from(s.show_soundings));
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What an entry holding `bytes` counts toward the byte bound.
fn cost(bytes: &[u8]) -> usize {
    bytes.len() + ENTRY_OVERHEAD_BYTES
}

/// Least-recently-used cache of encoded draw lists, bounded twice: by the
/// total of their byte lengths plus a fixed overhead per entry (so empty
/// lists count too), and by [`DRAW_LIST_CACHE_ENTRIES`] entries. A list
/// larger than the byte bound is not kept.
pub struct DrawListCache {
    lists: LruCache<CacheKey, Arc<Vec<u8>>>,
    held: usize,
    max_bytes: usize,
}

impl DrawListCache {
    pub fn new(max_bytes: usize) -> DrawListCache {
        DrawListCache {
            lists: LruCache::unbounded(),
            held: 0,
            max_bytes,
        }
    }

    /// The list for `key`, now the most recently used.
    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<Vec<u8>>> {
        self.lists.get(key).cloned()
    }

    /// Keeps `bytes` for `key`, dropping the least recently used lists
    /// until both bounds hold.
    pub fn insert(&mut self, key: CacheKey, bytes: Arc<Vec<u8>>) {
        if let Some(old) = self.lists.pop(&key) {
            self.held -= cost(&old);
        }
        let need = cost(&bytes);
        if need > self.max_bytes {
            return;
        }
        while self.held + need > self.max_bytes || self.lists.len() >= DRAW_LIST_CACHE_ENTRIES {
            match self.lists.pop_lru() {
                Some((_, old)) => self.held -= cost(&old),
                None => break,
            }
        }
        self.held += need;
        self.lists.put(key, bytes);
    }

    /// Total bytes held, per-entry overhead included.
    pub fn held_bytes(&self) -> usize {
        self.held
    }

    pub fn len(&self) -> usize {
        self.lists.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lists.is_empty()
    }

    pub fn clear(&mut self) {
        self.lists.clear();
        self.held = 0;
    }
}
