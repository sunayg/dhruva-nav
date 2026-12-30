// SPDX-License-Identifier: GPL-3.0-or-later

//! Stacks charts into 256 px PNG tiles, with a cache.
//!
//! Raster and vector charts share the quilt: the more detailed chart wins,
//! and at equal scale the vector chart wins. Vector charts (ENCs) draw
//! nothing here; a raster chart is clipped out wherever a selected ENC of
//! equal or finer scale covers the tile (a mask from the ENCs' coverage),
//! and the ENC layer is cut where a finer raster chart covers
//! ([`TileRenderer::vector_cells_for`]).

use crate::catalog::Catalog;
use crate::error::{ChartError, catch_panic};
use crate::palette::sea;
use crate::quilt::{Quilt, QuiltSettings, draw_key, too_rough};
use crate::source::{ChartKind, ChartSource};
use dhruva_core::{
    ColourMode, LatLon, RasterClip, TileId, lonlat_to_world_px, unwrap_lons, wrap_offsets,
};
use dhruva_s57::PACK_OVER_CM93_RANK;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use lru::LruCache;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const CACHE_TILES: usize = 512;
const OVERLAY_CACHE_TILES: usize = 256;
const MAX_ZOOM: u8 = 22;
/// Coverage rings are cut to the tile plus this margin (px) before filling
/// the clip mask, so far-off vertices never reach the rasteriser.
const MASK_MARGIN_PX: f64 = 16.0;

type Cache = LruCache<(TileId, ColourMode), Arc<Vec<u8>>>;
/// `None` is a cached "no overlay pack here".
type OverlayCache = LruCache<(TileId, ColourMode), Option<Arc<Vec<u8>>>>;
/// A band's tile; `None` is a cached "nothing of this band here". Keyed by
/// the band's index: the renderer is built anew whenever the folder order
/// or the bands change, so an index always means the same band.
type BandCache = LruCache<(TileId, ColourMode, u32), Option<Arc<Vec<u8>>>>;

/// One run of chart folders drawn as a single raster layer by
/// [`TileRenderer::render_band_png`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Band {
    /// The charts (by path) of the band's folders.
    pub charts: HashSet<PathBuf>,
    /// The bottom band also draws the sea and the base maps.
    pub with_base: bool,
}

/// Tile packs (MBTiles): drawn above the base map, under every KAP.
fn is_pack(c: &Arc<dyn ChartSource>) -> bool {
    c.info().kind == ChartKind::MbTiles
}

/// ENCs and CM93 sets: drawn from draw lists, not into the raster tile.
fn is_vector(c: &Arc<dyn ChartSource>) -> bool {
    c.as_vector().is_some() || c.as_cm93().is_some()
}

/// The scale `chart` is ranked by in `tile`. A base-layer tile pack says
/// what it draws there; it is asked only when `beside` says another chart is
/// in the tile, as otherwise its rank changes nothing.
fn drawn_scale(chart: &Arc<dyn ChartSource>, tile: TileId, beside: bool) -> u32 {
    if beside && is_pack(chart) && !chart.is_overlay_pack() {
        chart.scale_at(tile)
    } else {
        chart.info().scale
    }
}

/// Whether there is more than one chart in `charts`, base maps aside.
fn has_neighbours<'a>(charts: impl Iterator<Item = &'a Arc<dyn ChartSource>>) -> bool {
    charts
        .filter(|c| c.info().kind != ChartKind::Basemap)
        .nth(1)
        .is_some()
}

fn check_tile(tile: TileId) -> Result<(), ChartError> {
    if tile.z > MAX_ZOOM
        || u64::from(tile.x) >= 1u64 << tile.z
        || u64::from(tile.y) >= 1u64 << tile.z
    {
        return Err(ChartError::Unsupported("tile out of range".into()));
    }
    Ok(())
}

/// Draws tiles from a [`Catalog`]. Safe to call from several threads.
pub struct TileRenderer {
    catalog: Arc<Catalog>,
    /// The charts: overlay packs are hidden from it, so they never limit or
    /// cut another chart's range.
    quilt: Arc<Quilt>,
    /// The overlay packs: every other chart is hidden from it.
    overlay_quilt: Arc<Quilt>,
    cache: Mutex<Cache>,
    overlay_cache: Mutex<OverlayCache>,
    band_cache: Mutex<BandCache>,
    chart_failures: AtomicU64,
}

/// A drawn tile and whether it is final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn<T> {
    pub png: T,
    /// False when a chart failed to draw into it in a way that may pass
    /// (not damaged data): the tile is not cached and should be asked for
    /// again later, not kept (#110).
    pub complete: bool,
}

impl TileRenderer {
    pub fn new(catalog: Arc<Catalog>, settings: QuiltSettings) -> Self {
        let (overlays, others) = catalog.split_overlay_paths();
        let with_hidden = |extra: &std::collections::HashSet<std::path::PathBuf>| QuiltSettings {
            hidden: settings.hidden.union(extra).cloned().collect(),
            ..settings.clone()
        };
        TileRenderer {
            quilt: Arc::new(catalog.quilt(with_hidden(&overlays))),
            overlay_quilt: Arc::new(catalog.quilt(with_hidden(&others))),
            catalog,
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(CACHE_TILES).expect("non-zero"),
            )),
            overlay_cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(OVERLAY_CACHE_TILES).expect("non-zero"),
            )),
            band_cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(CACHE_TILES).expect("non-zero"),
            )),
            chart_failures: AtomicU64::new(0),
        }
    }

    /// The quilt of the charts (overlay packs are hidden from it).
    pub fn chart_quilt(&self) -> Arc<Quilt> {
        self.quilt.clone()
    }

    /// The quilt of the overlay packs (every other chart is hidden from it).
    pub fn overlay_quilt(&self) -> Arc<Quilt> {
        self.overlay_quilt.clone()
    }

    /// Count a chart's drawing result: damaged data draws the same every
    /// time, so the tile stays final; any other error leaves `all_ok`
    /// false so the tile is not cached.
    fn note_drawn(&self, drawn: Result<(), ChartError>, all_ok: &mut bool) {
        match drawn {
            Ok(()) => {}
            Err(ChartError::PartlyDamaged(_)) => {
                self.chart_failures.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {
                self.chart_failures.fetch_add(1, Ordering::Relaxed);
                *all_ok = false;
            }
        }
    }

    /// The quilt's detail setting (chart zoom modifier).
    pub fn detail(&self) -> i8 {
        self.quilt.settings().detail
    }

    /// How many times a chart failed to draw into a tile (the tile was still
    /// produced from the other charts).
    pub fn chart_failures(&self) -> u64 {
        self.chart_failures.load(Ordering::Relaxed)
    }

    /// The vector charts `tile` draws (ENCs and CM93 sets), bottom first,
    /// and where raster charts win over some of them (the draw list's
    /// `clip_out`; the builder cuts only the cells coarser than each clip's
    /// scale). Both empty when no ENC and no CM93 set is selected.
    ///
    /// Layers, top to bottom: overlay packs (a tile of their own), ENCs and
    /// KAPs, base-layer tile packs, CM93, the base map. A chart too rough for
    /// the zoom ([`too_rough`]) goes under finer CM93 cells: its clip says so
    /// (`rough`), and an ENC is put among the cells by the caller. So:
    /// - each selected KAP strictly more detailed than the coarsest vector
    ///   chart cuts it (with a CM93 set that is every KAP: CM93 ranks under
    ///   all, and the builder leaves any ENC finer than the KAP alone);
    /// - base-layer packs cut CM93 only, never an ENC (ruling R22), by
    ///   clipping at `PACK_OVER_CM93_RANK`; with no CM93 set none cuts;
    /// - overlay packs are not in this quilt: they never cut anything;
    /// - base maps never cut.
    pub fn vector_cells_for(&self, tile: TileId) -> (Vec<Arc<dyn ChartSource>>, Vec<RasterClip>) {
        self.vector_cells_in(tile, None)
    }

    /// The folder rank of the chart at `path` (0 is the top; `u32::MAX`
    /// when it has none, as with no saved order).
    pub fn folder_rank(&self, path: &std::path::Path) -> u32 {
        self.quilt.rank_of(path)
    }

    /// [`Self::vector_cells_for`] for the vector charts of one draw band
    /// (`only`, by path). The coarsest scale, whether a CM93 set is there
    /// and so which rasters cut are worked out over those cells alone. Each
    /// clip carries its chart's folder rank, and the builder applies it per
    /// cell (`build_draw_list_ranked`, with [`Self::folder_rank`] of each
    /// cell): a KAP below a cell's folder never cuts it. With no saved
    /// order all ranks are `u32::MAX` and every raster chart may cut, as
    /// without bands. The cells come lowest folder first, a folder's cells
    /// together.
    pub fn vector_cells_in_band(
        &self,
        tile: TileId,
        only: &HashSet<PathBuf>,
    ) -> (Vec<Arc<dyn ChartSource>>, Vec<RasterClip>) {
        self.vector_cells_in(tile, Some(only))
    }

    fn vector_cells_in(
        &self,
        tile: TileId,
        only: Option<&HashSet<PathBuf>>,
    ) -> (Vec<Arc<dyn ChartSource>>, Vec<RasterClip>) {
        let charts = self.catalog.charts_for(tile, &self.quilt);
        let cells: Vec<Arc<dyn ChartSource>> = charts
            .iter()
            .filter(|c| is_vector(c) && only.is_none_or(|o| o.contains(&c.info().path)))
            .cloned()
            .collect();
        let Some(coarsest) = cells.iter().map(|c| c.info().scale).max() else {
            return (Vec::new(), Vec::new());
        };
        let has_cm93 = cells.iter().any(|c| c.as_cm93().is_some());
        let clip_out = charts
            .iter()
            .filter_map(|c| {
                if is_vector(c) || c.info().kind == ChartKind::Basemap {
                    return None;
                }
                if is_pack(c) {
                    // A pack's bounds say little of where it has tiles, so
                    // it never cuts an ENC (ruling R22); it cuts CM93 only.
                    return has_cm93.then(|| {
                        // A CM93 set is beside it.
                        let scale = drawn_scale(c, tile, true);
                        RasterClip {
                            scale: PACK_OVER_CM93_RANK,
                            chart_scale: scale,
                            rough: too_rough(scale, tile.z),
                            rank: self.quilt.rank_of(&c.info().path),
                            rings: c.coverage(),
                        }
                    });
                }
                (c.info().scale < coarsest).then(|| RasterClip {
                    scale: c.info().scale,
                    chart_scale: c.info().scale,
                    rough: too_rough(c.info().scale, tile.z),
                    rank: self.quilt.rank_of(&c.info().path),
                    rings: c.coverage(),
                })
            })
            .collect();
        (cells, clip_out)
    }

    /// PNG bytes of `tile`. Sea first, then base maps, then tile packs and
    /// KAPs (never overlay packs: see [`TileRenderer::render_overlay_png`]):
    /// those too rough for the zoom, coarse to fine, then the other packs,
    /// then the other KAPs ([`draw_key`]). Each KAP is clipped out where a selected
    /// ENC of equal or finer scale covers. A chart that fails (or panics)
    /// is skipped for that tile.
    pub fn render_png(&self, tile: TileId, mode: ColourMode) -> Result<Arc<Vec<u8>>, ChartError> {
        self.render_png_full(tile, mode).map(|d| d.png)
    }

    /// [`Self::render_png`], and whether the tile is final.
    pub fn render_png_full(
        &self,
        tile: TileId,
        mode: ColourMode,
    ) -> Result<Drawn<Arc<Vec<u8>>>, ChartError> {
        check_tile(tile)?;
        let key = (tile, mode);
        if let Some(hit) = self.lock().get(&key) {
            return Ok(Drawn {
                png: hit.clone(),
                complete: true,
            });
        }
        // The lock is not held while drawing.
        let mut canvas = tiny_skia::Pixmap::new(256, 256)
            .ok_or_else(|| ChartError::Unsupported("cannot allocate tile".into()))?;
        let s = sea(mode);
        canvas.fill(tiny_skia::Color::from_rgba8(s[0], s[1], s[2], s[3]));
        let mut all_ok = true;
        let charts = self.catalog.charts_for(tile, &self.quilt);
        // Selected ENCs.
        let encs: Vec<&Arc<dyn ChartSource>> =
            charts.iter().filter(|c| c.as_vector().is_some()).collect();
        // The tiers of `draw_key` across all folders; inside a tier the
        // folder, then the rest of the key, as `Quilt::select`, but with a
        // pack ranked by what it draws here. Overlay packs are not in this
        // quilt.
        let mut raster: Vec<&Arc<dyn ChartSource>> =
            charts.iter().filter(|c| !is_vector(c)).collect();
        let beside = has_neighbours(charts.iter());
        raster.sort_by_cached_key(|c| {
            let i = c.info();
            let key = draw_key(i, drawn_scale(c, tile, beside), false, tile.z);
            (key.0, std::cmp::Reverse(self.quilt.rank_of(&i.path)), key)
        });
        self.draw_charts(tile, mode, &mut canvas, &raster, &encs, &mut all_ok);
        let png = Arc::new(encode_png(&canvas)?);
        if all_ok {
            // Two threads may draw the same tile; keep the first result so
            // both callers share one Arc afterwards.
            let mut cache = self.lock();
            if let Some(hit) = cache.get(&key) {
                return Ok(Drawn {
                    png: hit.clone(),
                    complete: true,
                });
            }
            cache.put(key, png.clone());
        }
        Ok(Drawn {
            png,
            complete: all_ok,
        })
    }

    /// Draw `charts` (none of them ENCs) into `canvas`, in order. Packs and
    /// CM93 sets are never clipped. A KAP is clipped out where a selected
    /// ENC of `encs` covers that is of equal or finer scale and draws above
    /// it (a lower folder rank) or in its folder (the same rank): an ENC
    /// below the KAP never cuts it. A chart that fails or panics is skipped;
    /// `all_ok` goes false when that failure may pass (see `note_drawn`).
    fn draw_charts(
        &self,
        tile: TileId,
        mode: ColourMode,
        canvas: &mut tiny_skia::Pixmap,
        charts: &[&Arc<dyn ChartSource>],
        encs: &[&Arc<dyn ChartSource>],
        all_ok: &mut bool,
    ) {
        // One mask per set of ENCs that clip; the set changes seldom.
        let mut mask_for: Option<(Vec<usize>, Clip)> = None;
        for chart in charts {
            let info = chart.info();
            if is_pack(chart) || info.kind == ChartKind::Cm93 {
                let drawn = catch_panic(|| chart.render_into(tile, mode, canvas));
                self.note_drawn(drawn, all_ok);
                continue;
            }
            let rank = self.quilt.rank_of(&info.path);
            let over: Vec<usize> = (0..encs.len())
                .filter(|&i| {
                    let e = encs[i].info();
                    e.scale <= info.scale && self.quilt.rank_of(&e.path) <= rank
                })
                .collect();
            let clip = if over.is_empty() {
                Clip::None
            } else {
                if mask_for.as_ref().is_none_or(|(n, _)| *n != over) {
                    let list: Vec<&Arc<dyn ChartSource>> = over.iter().map(|&i| encs[i]).collect();
                    mask_for = Some((over, coverage_clip_of(tile, &list)));
                }
                mask_for.as_ref().map_or(Clip::None, |(_, c)| c.clone())
            };
            let before = match &clip {
                Clip::Full => continue,
                Clip::None => None,
                Clip::Part(_) => Some(canvas.clone()),
            };
            // A panic in one chart's reader skips that chart, like an error.
            let drawn = catch_panic(|| chart.render_into(tile, mode, canvas));
            if let (Some(before), Clip::Part(mask)) = (before, &clip) {
                restore_under(canvas, &before, mask);
            }
            self.note_drawn(drawn, all_ok);
        }
    }

    /// PNG bytes of one band of chart folders for `tile`, or `None` when
    /// none of the band's charts is selected there (and `!band.with_base`).
    /// The canvas is transparent; with `with_base` it starts as sea and the
    /// base maps draw first. Raster charts (KAPs, packs, CM93 sets) of the
    /// band draw in the quilt's order, taken from the chart quilt and the
    /// overlay quilt together. ENCs are never drawn here (the app draws
    /// them), but they still cut KAPs: see [`Self::draw_charts`]. A chart
    /// that fails or panics is skipped for that tile.
    pub fn render_band_png(
        &self,
        tile: TileId,
        mode: ColourMode,
        band_index: u32,
        band: &Band,
    ) -> Result<Option<Arc<Vec<u8>>>, ChartError> {
        self.render_band_png_full(tile, mode, band_index, band)
            .map(|d| d.png)
    }

    /// [`Self::render_band_png`], and whether the tile is final.
    pub fn render_band_png_full(
        &self,
        tile: TileId,
        mode: ColourMode,
        band_index: u32,
        band: &Band,
    ) -> Result<Drawn<Option<Arc<Vec<u8>>>>, ChartError> {
        check_tile(tile)?;
        let key = (tile, mode, band_index);
        if let Some(hit) = self.lock_band().get(&key) {
            return Ok(Drawn {
                png: hit.clone(),
                complete: true,
            });
        }
        let selected = self.catalog.charts_for(tile, &self.quilt);
        let encs: Vec<&Arc<dyn ChartSource>> = selected
            .iter()
            .filter(|c| c.as_vector().is_some())
            .collect();
        let mut seen: HashSet<&std::path::Path> = HashSet::new();
        let overlay = self.catalog.charts_for(tile, &self.overlay_quilt);
        let mut raster: Vec<&Arc<dyn ChartSource>> = selected
            .iter()
            .chain(overlay.iter())
            .filter(|c| c.as_vector().is_none() && seen.insert(c.info().path.as_path()))
            .filter(|c| {
                if c.info().kind == ChartKind::Basemap {
                    band.with_base
                } else {
                    band.charts.contains(&c.info().path)
                }
            })
            .collect();
        // The order of `Quilt::select`, over both quilts' charts: overlay
        // packs draw over every other chart of their rank.
        // Vector charts of the tile count too: any chart beside a pack.
        let beside = has_neighbours(selected.iter().chain(overlay.iter()));
        raster.sort_by_cached_key(|c| {
            let i = c.info();
            (
                i.kind != ChartKind::Basemap,
                std::cmp::Reverse(self.quilt.rank_of(&i.path)),
                draw_key(i, drawn_scale(c, tile, beside), c.is_overlay_pack(), tile.z),
            )
        });
        let any_chart = raster.iter().any(|c| c.info().kind != ChartKind::Basemap);
        let mut all_ok = true;
        let result = if !any_chart && !band.with_base {
            None
        } else {
            let mut canvas = tiny_skia::Pixmap::new(256, 256)
                .ok_or_else(|| ChartError::Unsupported("cannot allocate tile".into()))?;
            if band.with_base {
                let s = sea(mode);
                canvas.fill(tiny_skia::Color::from_rgba8(s[0], s[1], s[2], s[3]));
            }
            self.draw_charts(tile, mode, &mut canvas, &raster, &encs, &mut all_ok);
            Some(Arc::new(encode_png(&canvas)?))
        };
        if all_ok {
            let mut cache = self.lock_band();
            if let Some(hit) = cache.get(&key) {
                return Ok(Drawn {
                    png: hit.clone(),
                    complete: true,
                });
            }
            cache.put(key, result.clone());
        }
        Ok(Drawn {
            png: result,
            complete: all_ok,
        })
    }

    /// Whether any overlay pack is in the catalog (and not hidden or
    /// outside the group): the app then asks for overlay tiles.
    pub fn has_overlay_packs(&self) -> bool {
        self.overlay_quilt.has_charts()
    }

    /// PNG bytes of the overlay packs for `tile`, on a transparent canvas,
    /// or `None` when none is picked. The app draws it over the vector
    /// charts. Coarse to fine, so the finest pack is drawn last. A pack
    /// that fails (or panics) is skipped for that tile.
    pub fn render_overlay_png(
        &self,
        tile: TileId,
        mode: ColourMode,
    ) -> Result<Option<Arc<Vec<u8>>>, ChartError> {
        self.render_overlay_png_full(tile, mode).map(|d| d.png)
    }

    /// [`Self::render_overlay_png`], and whether the tile is final.
    pub fn render_overlay_png_full(
        &self,
        tile: TileId,
        mode: ColourMode,
    ) -> Result<Drawn<Option<Arc<Vec<u8>>>>, ChartError> {
        check_tile(tile)?;
        let done = |png| {
            Ok(Drawn {
                png,
                complete: true,
            })
        };
        if !self.overlay_quilt.has_charts() {
            return done(None);
        }
        let key = (tile, mode);
        if let Some(hit) = self.lock_overlay().get(&key) {
            return done(hit.clone());
        }
        let packs: Vec<Arc<dyn ChartSource>> = self
            .catalog
            .charts_for(tile, &self.overlay_quilt)
            .into_iter()
            .filter(|c| is_pack(c) && c.is_overlay_pack())
            .collect();
        let mut all_ok = true;
        let result = if packs.is_empty() {
            None
        } else {
            let mut canvas = tiny_skia::Pixmap::new(256, 256)
                .ok_or_else(|| ChartError::Unsupported("cannot allocate tile".into()))?;
            let packs: Vec<&Arc<dyn ChartSource>> = packs.iter().collect();
            self.draw_charts(tile, mode, &mut canvas, &packs, &[], &mut all_ok);
            Some(Arc::new(encode_png(&canvas)?))
        };
        if all_ok {
            let mut cache = self.lock_overlay();
            if let Some(hit) = cache.get(&key) {
                return done(hit.clone());
            }
            cache.put(key, result.clone());
        }
        Ok(Drawn {
            png: result,
            complete: all_ok,
        })
    }

    fn lock_band(&self) -> std::sync::MutexGuard<'_, BandCache> {
        self.band_cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_overlay(&self) -> std::sync::MutexGuard<'_, OverlayCache> {
        self.overlay_cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Where vector charts cover a tile.
#[derive(Clone)]
enum Clip {
    None,
    Full,
    /// Coverage per pixel (0..=255).
    Part(Arc<tiny_skia::Mask>),
}

/// The part of `tile` the coverage of `charts` covers. Each chart's rings
/// are filled together, even-odd (a ring inside a ring is a hole); charts
/// are joined as a union, never even-odd across charts.
fn coverage_clip_of(tile: TileId, charts: &[&Arc<dyn ChartSource>]) -> Clip {
    let rings: Vec<Vec<Vec<LatLon>>> = charts.iter().map(|c| c.coverage()).collect();
    let refs: Vec<&[Vec<LatLon>]> = rings.iter().map(Vec::as_slice).collect();
    coverage_clip(tile, &refs, true)
}

/// Whether the union of `coverages` (one set of rings per chart, each read
/// even-odd) covers the whole of `tile`.
pub(crate) fn tile_fully_covered(tile: TileId, coverages: &[&[Vec<LatLon>]]) -> bool {
    // Not anti-aliased: a pixel counts when its centre is inside, so two
    // cells sharing an edge cover every pixel along it (anti-aliased, each
    // gives the seam pixel half and the pair reaches only 75%).
    matches!(coverage_clip(tile, coverages, false), Clip::Full)
}

/// The part of `tile` the coverages cover; see [`coverage_clip_of`].
fn coverage_clip(tile: TileId, coverages: &[&[Vec<LatLon>]], anti_alias: bool) -> Clip {
    let Some(mut mask) = tiny_skia::Mask::new(256, 256) else {
        return Clip::None;
    };
    let (ox, oy) = (f64::from(tile.x) * 256.0, f64::from(tile.y) * 256.0);
    let world = 256.0 * (1u64 << tile.z) as f64;
    for rings in coverages {
        let mut pb = tiny_skia::PathBuilder::new();
        for ring in rings.iter() {
            let Some(first) = ring.first() else {
                continue;
            };
            // Unwrapped from its first point, a ring across 180 degrees
            // keeps its shape; one 180 degrees wide or more has no sound
            // reading and covers nothing.
            let unwrapped = unwrap_lons(ring, first.lon);
            let xs = unwrapped.iter().map(|p| lonlat_to_world_px(*p, tile.z).0);
            let (min_x, max_x) =
                xs.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            if !(min_x.is_finite() && max_x.is_finite()) || max_x - min_x >= world / 2.0 {
                continue;
            }
            // One copy per world the ring meets the tile in.
            for off in wrap_offsets(
                min_x,
                max_x,
                world,
                ox - MASK_MARGIN_PX,
                ox + 256.0 + MASK_MARGIN_PX,
            ) {
                let pts: Vec<(f64, f64)> = unwrapped
                    .iter()
                    .map(|p| {
                        let (x, y) = lonlat_to_world_px(*p, tile.z);
                        (x + off - ox, y - oy)
                    })
                    .collect();
                // Each ring cut to the same square keeps the even-odd
                // count of every point inside it.
                let pts = clip_ring(&pts, -MASK_MARGIN_PX, 256.0 + MASK_MARGIN_PX);
                if pts.len() < 3 {
                    continue;
                }
                pb.move_to(pts[0].0 as f32, pts[0].1 as f32);
                for p in &pts[1..] {
                    pb.line_to(p.0 as f32, p.1 as f32);
                }
                pb.close();
            }
        }
        // One fill per chart: the mask keeps what earlier charts covered.
        if let Some(path) = pb.finish() {
            mask.fill_path(
                &path,
                tiny_skia::FillRule::EvenOdd,
                anti_alias,
                tiny_skia::Transform::identity(),
            );
        }
    }
    let d = mask.data();
    if d.iter().all(|&m| m == 0) {
        Clip::None
    } else if d.iter().all(|&m| m == 255) {
        Clip::Full
    } else {
        Clip::Part(Arc::new(mask))
    }
}

/// Sutherland-Hodgman: `ring` cut to the square `lo..=hi` on both axes.
fn clip_ring(ring: &[(f64, f64)], lo: f64, hi: f64) -> Vec<(f64, f64)> {
    type Inside = fn((f64, f64), f64) -> bool;
    type Cross = fn((f64, f64), (f64, f64), f64) -> (f64, f64);
    let at_x: Cross = |a, b, x| (x, a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0));
    let at_y: Cross = |a, b, y| (a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1), y);
    let edges: [(Inside, Cross, f64); 4] = [
        (|p, v| p.0 >= v, at_x, lo),
        (|p, v| p.0 <= v, at_x, hi),
        (|p, v| p.1 >= v, at_y, lo),
        (|p, v| p.1 <= v, at_y, hi),
    ];
    let mut out: Vec<(f64, f64)> = ring
        .iter()
        .copied()
        .filter(|p| p.0.is_finite() && p.1.is_finite())
        .collect();
    for (inside, cross, v) in edges {
        let input = std::mem::take(&mut out);
        let Some(&last) = input.last() else {
            break;
        };
        let mut prev = last;
        for &p in &input {
            match (inside(p, v), inside(prev, v)) {
                (true, true) => out.push(p),
                (true, false) => {
                    out.push(cross(prev, p, v));
                    out.push(p);
                }
                (false, true) => out.push(cross(prev, p, v)),
                (false, false) => {}
            }
            prev = p;
        }
    }
    out
}

/// Put back `before` where `mask` is set, in proportion to its coverage:
/// what a chart drew there is undone.
fn restore_under(
    canvas: &mut tiny_skia::Pixmap,
    before: &tiny_skia::Pixmap,
    mask: &tiny_skia::Mask,
) {
    let old = before.data();
    let px = canvas.data_mut();
    for (i, &cov) in mask.data().iter().enumerate() {
        if cov == 0 {
            continue;
        }
        let k = u32::from(cov);
        let at = i * 4..i * 4 + 4;
        // Premultiplied channels mix linearly.
        for (n, o) in px[at.clone()].iter_mut().zip(&old[at]) {
            *n = ((u32::from(*o) * k + u32::from(*n) * (255 - k) + 127) / 255) as u8;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ChartError;
    use crate::source::ChartInfo;
    use dhruva_core::{Bounds, LatLon};
    use std::path::PathBuf;

    /// A chart with fixed coverage rings.
    struct Fake {
        info: ChartInfo,
        rings: Vec<Vec<LatLon>>,
    }

    impl ChartSource for Fake {
        fn info(&self) -> &ChartInfo {
            &self.info
        }
        fn coverage(&self) -> Vec<Vec<LatLon>> {
            self.rings.clone()
        }
        fn render_into(
            &self,
            _: TileId,
            _: ColourMode,
            _: &mut tiny_skia::Pixmap,
        ) -> Result<(), ChartError> {
            Ok(())
        }
    }

    fn fake(rings: Vec<Vec<LatLon>>) -> Arc<dyn ChartSource> {
        Arc::new(Fake {
            info: ChartInfo {
                path: PathBuf::from("fake"),
                name: "fake".into(),
                kind: ChartKind::Enc,
                bounds: Bounds {
                    south: -17.0,
                    west: 179.9,
                    north: -16.0,
                    east: -179.9,
                },
                scale: 50_000,
            },
            rings,
        })
    }

    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }

    fn tile_at(p: LatLon, z: u8) -> TileId {
        let (x, y) = lonlat_to_world_px(p, z);
        TileId {
            z,
            x: (x / 256.0) as u32,
            y: (y / 256.0) as u32,
        }
    }

    fn kind(c: &Clip) -> &'static str {
        match c {
            Clip::None => "None",
            Clip::Full => "Full",
            Clip::Part(_) => "Part",
        }
    }

    #[test]
    fn coverage_mask_across_180() {
        // Lat -17..-16, lon 179.9 .. -179.9, ring points in order.
        let c = fake(vec![vec![
            ll(-17.0, 179.9),
            ll(-17.0, -179.9),
            ll(-16.0, -179.9),
            ll(-16.0, 179.9),
        ]]);
        let charts = [&c];
        for (lat, lon, want) in [
            (-16.5, 179.95, "Part"),
            (-16.5, -179.95, "Part"),
            (-16.5, 0.0, "None"),
        ] {
            let t = tile_at(ll(lat, lon), 2);
            assert_eq!(kind(&coverage_clip_of(t, &charts)), want, "at {lat},{lon}");
        }
        // The same at a deeper zoom.
        for lon in [179.95, -179.95] {
            let t = tile_at(ll(-16.5, lon), 8);
            assert_eq!(kind(&coverage_clip_of(t, &charts)), "Part", "z8 at {lon}");
        }
    }

    #[test]
    fn empty_coverage_covers_nothing() {
        // A cell that covers nothing reports no rings.
        let c = fake(vec![]);
        let t = tile_at(ll(-16.5, 179.95), 2);
        assert_eq!(kind(&coverage_clip_of(t, &[&c])), "None");
    }

    #[test]
    fn ring_180_wide_or_more_is_skipped() {
        // A ring 270 degrees wide (unwrapped) must not fill tiles.
        let c = fake(vec![vec![
            ll(-17.0, 0.0),
            ll(-17.0, 100.0),
            ll(-17.0, 200.0),
            ll(-17.0, 270.0),
            ll(-16.0, 270.0),
            ll(-16.0, 0.0),
        ]]);
        let t = tile_at(ll(-16.5, 50.0), 2);
        assert_eq!(kind(&coverage_clip_of(t, &[&c])), "None");
    }
}
