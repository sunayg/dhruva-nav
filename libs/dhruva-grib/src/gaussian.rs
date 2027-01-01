// SPDX-License-Identifier: GPL-3.0-or-later

//! Gaussian grids (regular and reduced) to a regular latitude/longitude grid.
//!
//! Rows of a Gaussian grid sit at latitudes that are not evenly spaced: they
//! are the arcsines of the roots of the Legendre polynomial of degree 2N.
//! The output grid has the longitude step of the source's finest row, the
//! same step in latitude, and starts at the first (northern) row, so no
//! output point lies outside the source rows.

use crate::grib2::sections::GridDef;

/// Largest N accepted. The finest operational Gaussian grids (ECMWF's N1280
/// and the like) are far below it; the latitudes of one grid this size take
/// about a second to compute.
pub const MAX_GAUSSIAN_N: u32 = 8000;
use crate::MAX_POINTS as MAX_OUT_POINTS;

/// Gaussian latitudes by N, so a file of many messages on one grid computes
/// them once.
#[derive(Default)]
pub(crate) struct LatCache {
    by_n: std::collections::HashMap<u32, Vec<f64>>,
    /// How many latitude sets were computed (for tests).
    #[cfg(test)]
    pub(crate) computed: usize,
}

impl LatCache {
    pub(crate) fn get(&mut self, n: u32) -> &[f64] {
        #[cfg(test)]
        if !self.by_n.contains_key(&n) {
            self.computed += 1;
        }
        self.by_n.entry(n).or_insert_with(|| gaussian_latitudes(n))
    }
}

/// The `2n` latitudes of a Gaussian grid with `n` parallels between a pole
/// and the equator, in degrees, north to south.
///
/// Newton's method on the Legendre polynomial of degree 2n. Empty for `n == 0`
/// and for `n` above [`MAX_GAUSSIAN_N`].
pub fn gaussian_latitudes(n: u32) -> Vec<f64> {
    if n > MAX_GAUSSIAN_N {
        return Vec::new();
    }
    let m = 2 * n as usize;
    let mut lats = vec![0.0; m];
    for i in 0..n as usize {
        // Standard first guess for the i-th root, counted from x = 1.
        let mut x = (std::f64::consts::PI * (i as f64 + 0.75) / (m as f64 + 0.5)).cos();
        for _ in 0..100 {
            let (p, dp) = legendre(m, x);
            let dx = p / dp;
            x -= dx;
            if dx.abs() < 1e-15 {
                break;
            }
        }
        let lat = x.clamp(-1.0, 1.0).asin().to_degrees();
        lats[i] = lat;
        lats[m - 1 - i] = -lat;
    }
    lats
}

/// P(m, x) and its derivative, by the three-term recurrence.
fn legendre(m: usize, x: f64) -> (f64, f64) {
    let mut p0 = 1.0;
    let mut p1 = x;
    for k in 2..=m {
        let kf = k as f64;
        let p2 = ((2.0 * kf - 1.0) * x * p1 - (kf - 1.0) * p0) / kf;
        p0 = p1;
        p1 = p2;
    }
    let dp = m as f64 * (x * p1 - p0) / (x * x - 1.0);
    (p1, dp)
}

/// One source row, in output order (north to south, west to east).
struct Row<'a> {
    lat: f64,
    data: Vec<f32>,
    _src: std::marker::PhantomData<&'a ()>,
}

/// Regrid a Gaussian grid (regular, or reduced when it has a point list) to
/// a regular latitude/longitude grid.
///
/// `values` are in the file's scan order, as `unpack` returns them. Each
/// output point is bilinear: reduced rows are interpolated along the row
/// first, then between the two rows on either side. A missing value (`NaN`)
/// gives `NaN` wherever it takes part with a non-zero weight. Longitudes are
/// kept as the source writes them (0..360 stays 0..360). The output scan is
/// west to east, north to south.
pub fn gaussian_to_latlon(grid: &GridDef, values: &[f32]) -> Result<(GridDef, Vec<f32>), String> {
    regrid(grid, values, MAX_OUT_POINTS, &mut LatCache::default())
}

/// [`gaussian_to_latlon`] with the output limited to `max_out` points and the
/// Gaussian latitudes taken from (and kept in) `cache`.
pub(crate) fn regrid(
    grid: &GridDef,
    values: &[f32],
    max_out: u64,
    cache: &mut LatCache,
) -> Result<(GridDef, Vec<f32>), String> {
    let GridDef::Gaussian {
        ni,
        nj,
        lat1,
        lon1,
        lat2,
        lon2,
        n,
        scan,
        pl,
        ..
    } = grid
    else {
        return Err("not a Gaussian grid".into());
    };
    let (ni, nj, n, scan) = (*ni, *nj, *n, *scan);
    if n == 0 || n > MAX_GAUSSIAN_N {
        return Err(format!(
            "Gaussian number N = {n} is not supported (the limit is {MAX_GAUSSIAN_N})"
        ));
    }
    if nj == 0 || nj > 2 * n {
        return Err(format!("{nj} rows do not fit a Gaussian grid with N = {n}"));
    }
    if scan & 0x30 != 0 {
        return Err("this scan order is not supported for Gaussian grids".into());
    }

    // Points on each row.
    let counts: Vec<usize> = match pl {
        Some(pl) => {
            if pl.len() != nj as usize {
                return Err(format!("{} point counts for {nj} rows", pl.len()));
            }
            pl.iter().map(|&c| c as usize).collect()
        }
        None => {
            if ni == 0 {
                return Err("reduced Gaussian grid without a point list".into());
            }
            vec![ni as usize; nj as usize]
        }
    };
    if counts.contains(&0) {
        return Err("a row has no points".into());
    }
    let total: u64 = counts.iter().map(|&c| c as u64).sum();
    if total != values.len() as u64 {
        return Err(format!(
            "grid has {total} points but {} values were given",
            values.len()
        ));
    }
    let max_pl = *counts.iter().max().unwrap_or(&1);

    // Which Gaussian latitudes the rows have.
    let full = cache.get(n);
    let i0 = (0..full.len())
        .min_by(|&a, &b| {
            (full[a] - lat1)
                .abs()
                .partial_cmp(&(full[b] - lat1).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .ok_or("no Gaussian latitudes")?;
    let gap = if i0 + 1 < full.len() {
        full[i0] - full[i0 + 1]
    } else {
        full[i0 - 1] - full[i0]
    };
    if (full[i0] - lat1).abs() > 0.5 * gap {
        return Err(format!(
            "first latitude {lat1} is not a Gaussian latitude for N = {n}"
        ));
    }
    // Rows run south to north when the second latitude is above the first
    // (or, with one row's worth of doubt, when the scan flag says so).
    let northward = if nj > 1 && (lat2 - lat1).abs() > 1e-9 {
        lat2 > lat1
    } else {
        scan & 0x40 != 0
    };
    let lat_of = |r: usize| -> Result<f64, String> {
        let idx = if northward {
            i0.checked_sub(r)
        } else {
            Some(i0 + r)
        };
        idx.and_then(|i| full.get(i))
            .copied()
            .ok_or_else(|| "rows run past the poles".to_string())
    };

    // Longitudes: the row's first point is the west end unless the scan runs
    // east to west, in which case the rows are turned round.
    let reversed = scan & 0x80 != 0;
    let (west, east) = if reversed {
        (*lon2, *lon1)
    } else {
        (*lon1, *lon2)
    };
    let mut span = east - west;
    if span < 0.0 {
        span += 360.0;
    }
    let global = span + 360.0 / max_pl as f64 >= 360.0 - 0.01;
    let row_step = |count: usize| -> f64 {
        if global {
            360.0 / count as f64
        } else if count > 1 {
            span / (count - 1) as f64
        } else {
            0.0
        }
    };
    let step = row_step(max_pl);
    if step.is_nan() || step <= 0.0 || step.is_infinite() {
        return Err("the grid has one column; there is no step to regrid at".into());
    }

    // Cut the values into rows, north to south.
    let mut rows: Vec<Row> = Vec::with_capacity(nj as usize);
    let mut at = 0usize;
    for (r, &c) in counts.iter().enumerate() {
        let mut data = values[at..at + c].to_vec();
        at += c;
        if reversed {
            data.reverse();
        }
        rows.push(Row {
            lat: lat_of(r)?,
            data,
            _src: std::marker::PhantomData,
        });
    }
    if northward {
        rows.reverse();
    }

    // Output grid.
    let lat_n = rows[0].lat;
    let lat_s = rows[rows.len() - 1].lat;
    let out_nj = ((lat_n - lat_s) / step + 1e-9).floor() as u64 + 1;
    let out_ni = max_pl as u64;
    if out_ni * out_nj > max_out.min(MAX_OUT_POINTS) {
        return Err(format!("output grid would have {} points", out_ni * out_nj));
    }
    let (out_ni, out_nj) = (out_ni as usize, out_nj as usize);

    let mut out = Vec::with_capacity(out_ni * out_nj);
    let mut upper = 0usize;
    for k in 0..out_nj {
        let lat = (lat_n - k as f64 * step).max(lat_s);
        while upper + 2 < rows.len() && rows[upper + 1].lat >= lat {
            upper += 1;
        }
        let (a, b, t) = if rows.len() == 1 {
            (0, 0, 0.0)
        } else {
            let (ra, rb) = (&rows[upper], &rows[upper + 1]);
            (
                upper,
                upper + 1,
                ((ra.lat - lat) / (ra.lat - rb.lat)).clamp(0.0, 1.0),
            )
        };
        for c in 0..out_ni {
            let dlon = c as f64 * step;
            let va = sample(&rows[a].data, dlon, row_step(rows[a].data.len()), global);
            let v = if t < 1e-9 {
                va
            } else {
                let vb = sample(&rows[b].data, dlon, row_step(rows[b].data.len()), global);
                if t > 1.0 - 1e-9 {
                    vb
                } else if va.is_nan() || vb.is_nan() {
                    f32::NAN
                } else {
                    (f64::from(va) * (1.0 - t) + f64::from(vb) * t) as f32
                }
            };
            out.push(v);
        }
    }

    let lat_last = (lat_n - (out_nj - 1) as f64 * step).max(lat_s);
    Ok((
        GridDef::LatLon {
            ni: out_ni as u32,
            nj: out_nj as u32,
            lat1: lat_n,
            lon1: west,
            lat2: lat_last,
            lon2: west + (out_ni - 1) as f64 * step,
            di: step,
            dj: step,
            scan: 0,
        },
        out,
    ))
}

/// Linear interpolation along one row, `dlon` degrees east of its first point.
fn sample(row: &[f32], dlon: f64, row_step: f64, global: bool) -> f32 {
    let n = row.len();
    if n == 1 || row_step <= 0.0 {
        return row[0];
    }
    let pos = dlon / row_step;
    let (i0, frac) = if global {
        let p = pos.rem_euclid(n as f64);
        let i = (p.floor() as usize).min(n - 1);
        (i, p - i as f64)
    } else {
        let p = pos.clamp(0.0, (n - 1) as f64);
        let i = (p.floor() as usize).min(n - 2);
        (i, p - i as f64)
    };
    let v0 = row[i0];
    if frac < 1e-9 {
        return v0;
    }
    let v1 = row[(i0 + 1) % n];
    if frac > 1.0 - 1e-9 {
        return v1;
    }
    if v0.is_nan() || v1.is_nan() {
        return f32::NAN;
    }
    (f64::from(v0) * (1.0 - frac) + f64::from(v1) * frac) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latitudes_of_one_n_are_computed_once() {
        let mut c = LatCache::default();
        let a = c.get(48).to_vec();
        assert_eq!(c.get(48), a.as_slice());
        assert_eq!(c.computed, 1);
        c.get(64);
        assert_eq!(c.computed, 2);
    }

    #[test]
    fn n_above_the_limit_gives_no_latitudes() {
        assert!(gaussian_latitudes(MAX_GAUSSIAN_N + 1).is_empty());
    }
}
