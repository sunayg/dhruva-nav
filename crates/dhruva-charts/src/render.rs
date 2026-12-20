// SPDX-License-Identifier: GPL-3.0-or-later

//! Stacks charts into 256 px PNG tiles, with a cache.

use crate::catalog::Catalog;
use crate::error::{ChartError, catch_panic};
use crate::palette::sea;
use crate::quilt::{Quilt, QuiltSettings};
use dhruva_core::{ColourMode, TileId};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const CACHE_TILES: usize = 512;
const MAX_ZOOM: u8 = 22;

type Cache = LruCache<(TileId, ColourMode), Arc<Vec<u8>>>;

/// Draws tiles from a [`Catalog`]. Safe to call from several threads.
pub struct TileRenderer {
    catalog: Arc<Catalog>,
    quilt: Quilt,
    cache: Mutex<Cache>,
    chart_failures: AtomicU64,
}

impl TileRenderer {
    pub fn new(catalog: Arc<Catalog>, settings: QuiltSettings) -> Self {
        TileRenderer {
            quilt: catalog.quilt(settings),
            catalog,
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(CACHE_TILES).expect("non-zero"),
            )),
            chart_failures: AtomicU64::new(0),
        }
    }

    /// How many times a chart failed to draw into a tile (the tile was still
    /// produced from the other charts).
    pub fn chart_failures(&self) -> u64 {
        self.chart_failures.load(Ordering::Relaxed)
    }

    /// PNG bytes of `tile`. Sea first, then each chart coarse to fine. A chart
    /// that fails (or panics) is skipped for that tile.
    pub fn render_png(&self, tile: TileId, mode: ColourMode) -> Result<Arc<Vec<u8>>, ChartError> {
        if tile.z > MAX_ZOOM
            || u64::from(tile.x) >= 1u64 << tile.z
            || u64::from(tile.y) >= 1u64 << tile.z
        {
            return Err(ChartError::Unsupported("tile out of range".into()));
        }
        let key = (tile, mode);
        if let Some(hit) = self.lock().get(&key) {
            return Ok(hit.clone());
        }
        // The lock is not held while drawing.
        let mut canvas = tiny_skia::Pixmap::new(256, 256)
            .ok_or_else(|| ChartError::Unsupported("cannot allocate tile".into()))?;
        let s = sea(mode);
        canvas.fill(tiny_skia::Color::from_rgba8(s[0], s[1], s[2], s[3]));
        let mut all_ok = true;
        for chart in self.catalog.charts_for(tile, &self.quilt) {
            // A panic in one chart's reader skips that chart, like an error.
            match catch_panic(|| chart.render_into(tile, mode, &mut canvas)) {
                Ok(()) => {}
                // Damaged data draws the same every time: the tile is final.
                Err(ChartError::PartlyDamaged(_)) => {
                    self.chart_failures.fetch_add(1, Ordering::Relaxed);
                }
                Err(_) => {
                    self.chart_failures.fetch_add(1, Ordering::Relaxed);
                    all_ok = false;
                }
            }
        }
        let png = Arc::new(encode_png(&canvas)?);
        if all_ok {
            // Two threads may draw the same tile; keep the first result so
            // both callers share one Arc afterwards.
            let mut cache = self.lock();
            if let Some(hit) = cache.get(&key) {
                return Ok(hit.clone());
            }
            cache.put(key, png.clone());
        }
        Ok(png)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn encode_png(canvas: &tiny_skia::Pixmap) -> Result<Vec<u8>, ChartError> {
    let mut rgba = Vec::with_capacity(256 * 256 * 4);
    for p in canvas.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&rgba, 256, 256, ExtendedColorType::Rgba8)
        .map_err(|e| ChartError::Unsupported(format!("PNG encoding failed: {e}")))?;
    Ok(out)
}
