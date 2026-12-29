// SPDX-License-Identifier: GPL-3.0-or-later

//! The line where the wind reaches a gale (34 kn), outlined and labelled
//! (wind look design §3). It is drawn over a wind wash: it is what tells a
//! strong wind from a gale without colour. The contour is made as the
//! isobars are ([`super::isolines`]).

use dhruva_s52::drawlist::{DrawItem, LineKind};

use super::glyphs::{self, GALE_KN, INK, OUTLINE, OUTLINE_PX};
use super::isolines::{Seg, chains, contour, raster};
use super::{Job, Over, Sink, barbs, lat_lon, tile_units};

/// The label's text and its size, in logical pixels.
pub const GALE_LABEL: &str = "Gale";
const TEXT_PX: f32 = 11.0;
/// Half the width and height of the label, with its outline.
const HALF_W: f64 = 13.0;
const HALF_H: f64 = 7.0;
/// Where the label may sit, in pixels below the line: on it, else just
/// beside it, so a row of barbs along the line does not take its name away.
const OFFSETS: [f64; 5] = [0.0, -11.0, 11.0, -21.0, 21.0];
/// One label in each block of this many pixels, at most.
const BLOCK_PX: i64 = 512;

/// The points of the barbs round a label block, on the world: where a label
/// must not be. The same for every tile that works the block out.
fn barb_marks(job: &Job, block: (i64, i64)) -> Result<Vec<[f64; 2]>, Over> {
    let step = barbs::step_px(&job.sizes, job.tile.z);
    let reach = f64::from(job.sizes.staff + job.sizes.barb) + HALF_W;
    let (x0, y0) = ((block.0 * BLOCK_PX) as f64, (block.1 * BLOCK_PX) as f64);
    let size = 256.0 * (1u64 << job.tile.z) as f64;
    let mut at = Vec::new();
    let mut ky = ((y0 - reach) / step - 0.5).ceil();
    while (ky + 0.5) * step < y0 + BLOCK_PX as f64 + reach {
        let mut kx = ((x0 - reach) / step - 0.5).ceil();
        while (kx + 0.5) * step < x0 + BLOCK_PX as f64 + reach {
            let (wx, wy) = ((kx + 0.5) * step, (ky + 0.5) * step);
            if (0.0..size).contains(&wy) {
                at.push((wx, wy));
            }
            kx += 1.0;
        }
        ky += 1.0;
    }
    let points: Vec<(f64, f64)> = at
        .iter()
        .map(|&(wx, wy)| lat_lon(wx, wy, job.tile.z))
        .collect();
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let values = job.sample(&points)?;
    let mut marks = Vec::new();
    for ((&(wx, wy), &(lat, _)), v) in at.iter().zip(&points).zip(values.as_chunks::<2>().0.iter())
    {
        let Some((id, turn)) = barbs::barb_at(job, v[0], v[1], lat) else {
            continue;
        };
        let Some(shape) = glyphs::shape(id, &job.sizes) else {
            continue;
        };
        let (sin, cos) = f64::from(turn).to_radians().sin_cos();
        let place = |p: [f32; 2]| {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            [wx + x * cos - y * sin, wy + x * sin + y * cos]
        };
        let tips = shape.fills.iter().map(|f| vec![f[0], f[2], f[1]]);
        for line in shape.lines.iter().cloned().chain(tips) {
            for seg in line.windows(2) {
                let (a, b) = (place(seg[0]), place(seg[1]));
                let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 3.0).ceil().max(1.0);
                for i in 0..=n as usize {
                    let t = i as f64 / n;
                    marks.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                }
            }
        }
    }
    Ok(marks)
}

/// Whether a label centred on `at` would lie on one of `marks`.
fn covers_a_barb(at: [f64; 2], marks: &[[f64; 2]]) -> bool {
    let m = f64::from(OUTLINE_PX) + 1.0;
    marks
        .iter()
        .any(|p| (p[0] - at[0]).abs() < HALF_W + m && (p[1] - at[1]).abs() < HALF_H + m)
}

/// The gale line of a tile of a wind field.
pub(super) fn tile(job: &Job, sink: &mut Sink) -> Result<(), Over> {
    let (tx0, ty0) = (i64::from(job.tile.x) * 256, i64::from(job.tile.y) * 256);
    // Whole blocks, so a block's label is the same from every tile of it.
    let block = (tx0.div_euclid(BLOCK_PX), ty0.div_euclid(BLOCK_PX));
    let x = (block.0 * BLOCK_PX, (block.0 + 1) * BLOCK_PX);
    let y = (block.1 * BLOCK_PX, (block.1 + 1) * BLOCK_PX);
    let r = raster(job, x, y, |v| v / super::ramps::KN)?;
    let Some(segs) = contour(&r, x, y, GALE_KN, (tx0, ty0), sink) else {
        return Ok(());
    };
    if segs.is_empty() {
        return Ok(());
    }
    // The label: on the line, near the middle of the block, on no barb.
    let marks = barb_marks(job, block)?;
    let centre = [(x.0 + BLOCK_PX / 2) as f64, (y.0 + BLOCK_PX / 2) as f64];
    let away = |p: [f64; 2]| (p[0] - centre[0]).hypot(p[1] - centre[1]);
    let inside = |p: [f64; 2]| {
        let edge =
            |v: f64, lo: i64, hi: i64, half: f64| v - half >= lo as f64 && v + half <= hi as f64;
        edge(p[0], x.0, x.1, HALF_W) && edge(p[1], y.0, y.1, HALF_H)
    };
    let mut mids: Vec<[f64; 2]> = segs.iter().map(|s| s.mid).filter(|p| inside(*p)).collect();
    mids.sort_by(|a, b| {
        away(*a)
            .total_cmp(&away(*b))
            .then(a[0].total_cmp(&b[0]))
            .then(a[1].total_cmp(&b[1]))
    });
    // The label and the point of the line it names.
    let label = OFFSETS.iter().find_map(|dy| {
        mids.iter()
            .map(|p| [p[0], p[1] + dy])
            .find(|at| inside(*at) && !covers_a_barb(*at, &marks))
    });
    let near: Vec<&Seg> = segs.iter().filter(|s| s.near).collect();
    let mut runs: Vec<Vec<[f32; 2]>> = Vec::new();
    for chain in chains(&near) {
        let mut run = Vec::new();
        for key in chain {
            let p = r.crossing(key, GALE_KN);
            let hidden =
                label.is_some_and(|l| (p[0] - l[0]).abs() < HALF_W && (p[1] - l[1]).abs() < HALF_H);
            if hidden {
                if run.len() >= 2 {
                    runs.push(std::mem::take(&mut run));
                }
                run.clear();
            } else {
                run.push(tile_units(job.tile, p[0], p[1]));
            }
        }
        if run.len() >= 2 {
            runs.push(run);
        }
    }
    // Every outline first, so no run's outline crosses another's ink.
    for (colour, width_px) in [
        (OUTLINE, job.sizes.line + 2.0 * OUTLINE_PX),
        (INK, job.sizes.line),
    ] {
        for points in &runs {
            sink.push(DrawItem::Line {
                colour,
                width_px,
                dash: LineKind::Solid,
                points: points.clone(),
            });
        }
    }
    if let Some(l) = label
        && (tx0 as f64..(tx0 + 256) as f64).contains(&l[0])
        && (ty0 as f64..(ty0 + 256) as f64).contains(&l[1])
    {
        sink.push(DrawItem::Text {
            text: GALE_LABEL.into(),
            at: tile_units(job.tile, l[0], l[1]),
            offset_px: [0.0, 0.0],
            size_px: TEXT_PX,
            colour: INK,
            hjust: 1,
            vjust: 2,
            important: true,
        });
    }
    Ok(())
}
