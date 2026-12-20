// SPDX-License-Identifier: GPL-3.0-or-later

//! A bounded cache of encoded draw lists.

use crate::S52Settings;
use dhruva_core::TileId;
use lru::LruCache;
use std::sync::Arc;

/// The most encoded draw-list bytes a [`DrawListCache`] holds (64 MiB).
pub const DRAW_LIST_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// What a draw list depends on: the tile, the S-52 settings, the pixel
/// density and the generation of the chart set (the caller bumps it when
/// cells are added, removed or re-prepared).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub tile: TileId,
    pub settings_hash: u64,
    pub px_per_mm_bits: u32,
    pub generation: u64,
}

impl CacheKey {
    pub fn new(tile: TileId, settings: &S52Settings, px_per_mm: f32, generation: u64) -> Self {
        CacheKey {
            tile,
            settings_hash: settings_hash(settings),
            px_per_mm_bits: px_per_mm.to_bits(),
            generation,
        }
    }
}

/// FNV-1a over the settings' fields: stable across runs and Rust versions.
pub fn settings_hash(s: &S52Settings) -> u64 {
    let mut bytes = Vec::with_capacity(26);
    for v in [s.shallow_m, s.safety_m, s.deep_m] {
        bytes.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    bytes.push(s.category as u8);
    bytes.push(u8::from(s.text));
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Least-recently-used cache of encoded draw lists, bounded by the total
/// of their byte lengths. A list larger than the bound is not kept.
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
    /// until the total fits.
    pub fn insert(&mut self, key: CacheKey, bytes: Arc<Vec<u8>>) {
        if let Some(old) = self.lists.pop(&key) {
            self.held -= old.len();
        }
        if bytes.len() > self.max_bytes {
            return;
        }
        while self.held + bytes.len() > self.max_bytes {
            match self.lists.pop_lru() {
                Some((_, old)) => self.held -= old.len(),
                None => break,
            }
        }
        self.held += bytes.len();
        self.lists.put(key, bytes);
    }

    /// Total bytes held.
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
