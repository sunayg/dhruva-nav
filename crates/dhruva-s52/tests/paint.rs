// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine painter: draw lists to `tiny-skia` pixmaps.

use dhruva_core::{ColourMode, LatLon, TileId, lonlat_to_world_px};
use dhruva_s52::drawlist::{DrawItem, DrawList, LineKind};
use dhruva_s52::{
    DisplayCategory, LOGICAL_PX_PER_MM, Library, RASTER_MM_PER_PX, S52Settings, UNKNOWN_COLOUR,
    VectorRequest, build_draw_list, paint,
};
use tiny_skia::Pixmap;

const PPM: f32 = LOGICAL_PX_PER_MM;

fn lib() -> &'static Library {
    Library::builtin()
}

fn colour(token: &str) -> u16 {
    lib()
        .colour_tokens()
        .iter()
        .position(|t| t == token)
        .unwrap_or_else(|| panic!("no colour {token}")) as u16
}

fn canvas() -> Pixmap {
    Pixmap::new(256, 256).unwrap()
}

/// Straight (not premultiplied) RGBA of one pixel.
fn px(p: &Pixmap, x: u32, y: u32) -> [u8; 4] {
    let c = p.pixel(x, y).unwrap().demultiply();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn painted(p: &Pixmap, x: u32, y: u32) -> bool {
    p.pixel(x, y).unwrap().alpha() > 0
}

fn whole_tile(colour: u16) -> DrawItem {
    DrawItem::Triangles {
        colour,
        alpha: 255,
        vertices: vec![
            [0.0, 0.0],
            [4096.0, 0.0],
            [4096.0, 4096.0],
            [0.0, 0.0],
            [4096.0, 4096.0],
            [0.0, 4096.0],
        ],
    }
}

fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<[f32; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn draw(items: Vec<DrawItem>, mode: ColourMode, ppm: f32) -> Pixmap {
    let mut c = canvas();
    paint(&DrawList { items }, lib(), mode, ppm, &mut c);
    c
}

#[test]
fn triangle_fills_pixels() {
    let c = draw(vec![whole_tile(colour("DEPDW"))], ColourMode::Day, PPM);
    let want = lib().colour("DEPDW", ColourMode::Day);
    for (x, y) in [(0, 0), (128, 128), (255, 255), (10, 200)] {
        assert_eq!(px(&c, x, y), want, "pixel {x},{y}");
    }
}

#[test]
fn triangle_alpha_is_opacity() {
    let c = draw(
        vec![DrawItem::Triangles {
            colour: colour("DEPDW"),
            alpha: 128,
            vertices: vec![[0.0, 0.0], [4096.0, 0.0], [0.0, 4096.0]],
        }],
        ColourMode::Day,
        PPM,
    );
    let a = px(&c, 20, 20)[3];
    assert!((126..=130).contains(&a), "alpha {a}");
}

#[test]
fn shared_triangle_edges_leave_no_seam() {
    // Two half-alpha triangles of one item share the diagonal: no pixel
    // on it is painted twice (darker) or missed (lighter).
    let c = draw(
        vec![DrawItem::Triangles {
            colour: colour("DEPDW"),
            alpha: 128,
            vertices: vec![
                [0.0, 0.0],
                [4096.0, 0.0],
                [4096.0, 4096.0],
                [4096.0, 4096.0],
                [0.0, 4096.0],
                [0.0, 0.0],
            ],
        }],
        ColourMode::Day,
        PPM,
    );
    let first = px(&c, 0, 0);
    assert!(first[3] > 0);
    for i in 0..256 {
        assert_eq!(px(&c, i, i), first, "diagonal pixel {i}");
    }
}

#[test]
fn unknown_colour_is_magenta() {
    let c = draw(vec![whole_tile(60_000)], ColourMode::Day, PPM);
    assert_eq!(px(&c, 128, 128), UNKNOWN_COLOUR);
}

#[test]
fn clip_out_leaves_pixels_untouched() {
    let c = draw(
        vec![
            DrawItem::ClipOut {
                rings: vec![square(1024.0, 1024.0, 3072.0, 3072.0)],
            },
            whole_tile(colour("DEPDW")),
        ],
        ColourMode::Day,
        PPM,
    );
    assert!(!painted(&c, 128, 128), "inside the clip-out");
    assert!(!painted(&c, 70, 180));
    assert!(painted(&c, 10, 10), "outside the clip-out");
    assert!(painted(&c, 250, 128));
}

#[test]
fn clip_out_is_even_odd() {
    // A ring inside a ring is a hole: it stays visible.
    let c = draw(
        vec![
            DrawItem::ClipOut {
                rings: vec![
                    square(512.0, 512.0, 3584.0, 3584.0),
                    square(1536.0, 1536.0, 2560.0, 2560.0),
                ],
            },
            whole_tile(colour("DEPDW")),
        ],
        ColourMode::Day,
        PPM,
    );
    assert!(painted(&c, 128, 128), "the hole is drawn");
    assert!(!painted(&c, 64, 64), "the ring is cut");
    assert!(painted(&c, 5, 5), "outside is drawn");
}

#[test]
fn clip_outs_add_up_and_clip_reset_clears_them() {
    let item = |c| DrawItem::Line {
        colour: c,
        width_px: 4.0,
        dash: LineKind::Solid,
        points: vec![[0.0, 2048.0], [4096.0, 2048.0]],
    };
    let c = draw(
        vec![
            DrawItem::ClipOut {
                rings: vec![square(0.0, 0.0, 1024.0, 4096.0)],
            },
            DrawItem::ClipOut {
                rings: vec![square(3072.0, 0.0, 4096.0, 4096.0)],
            },
            item(colour("DEPDW")),
            DrawItem::ClipReset,
            DrawItem::Symbol {
                id: lib().symbol("SOUNDG10").unwrap().id,
                at: [512.0, 1024.0],
                rotation_deg: 0.0,
                size: 1.0,
            },
        ],
        ColourMode::Day,
        PPM,
    );
    assert!(!painted(&c, 30, 128), "first clip-out");
    assert!(!painted(&c, 230, 128), "second clip-out");
    assert!(painted(&c, 128, 128), "between them");
    let sym = (0..256).any(|x| (0..256).any(|y| x < 64 && y < 100 && painted(&c, x, y)));
    assert!(
        sym,
        "after ClipReset the symbol draws inside the old clip-out"
    );
}

#[test]
fn clip_out_cuts_symbols_and_text() {
    let items = |clip: bool| {
        let mut v = Vec::new();
        if clip {
            v.push(DrawItem::ClipOut {
                rings: vec![square(0.0, 0.0, 4096.0, 4096.0)],
            });
        }
        v.push(DrawItem::Symbol {
            id: lib().symbol("BOYLAT13").unwrap().id,
            at: [2048.0, 2048.0],
            rotation_deg: 0.0,
            size: 1.0,
        });
        v.push(DrawItem::Text {
            text: "Hello".into(),
            at: [1024.0, 1024.0],
            offset_px: [0.0, 0.0],
            size_px: 14.0,
            colour: colour("CHBLK"),
            hjust: 1,
            vjust: 2,
            important: false,
        });
        v
    };
    let open = draw(items(false), ColourMode::Day, PPM);
    assert!(open.pixels().iter().any(|p| p.alpha() > 0));
    let shut = draw(items(true), ColourMode::Day, PPM);
    assert!(shut.pixels().iter().all(|p| p.alpha() == 0));
}

/// Runs of painted pixels along row `y`, as (painted, length).
fn runs(c: &Pixmap, y: u32) -> Vec<(bool, u32)> {
    let mut out: Vec<(bool, u32)> = Vec::new();
    for x in 0..c.width() {
        let on = painted(c, x, y);
        match out.last_mut() {
            Some((o, n)) if *o == on => *n += 1,
            _ => out.push((on, 1)),
        }
    }
    out
}

#[test]
fn dash_and_dot_lengths_follow_px_per_mm() {
    for (dash, on_mm, off_mm) in [(LineKind::Dash, 1.98, 1.02), (LineKind::Dot, 0.5, 0.5)] {
        let ppm = 10.0;
        let c = draw(
            vec![DrawItem::Line {
                colour: colour("CHBLK"),
                width_px: 2.0,
                dash,
                points: vec![[0.0, 2056.0], [4096.0, 2056.0]],
            }],
            ColourMode::Day,
            ppm,
        );
        let r = runs(&c, 128);
        // Inner runs (not cut by the canvas edge).
        let inner = &r[1..r.len() - 1];
        assert!(inner.len() >= 4, "{dash:?}: {r:?}");
        for &(on, n) in inner {
            let want = if on { on_mm * ppm } else { off_mm * ppm };
            assert!(
                (n as f32 - want).abs() <= 1.5,
                "{dash:?}: run {on} {n} px, want {want}: {r:?}"
            );
        }
    }
}

#[test]
fn solid_line_is_continuous_across_vertices() {
    let c = draw(
        vec![DrawItem::Line {
            colour: colour("CHBLK"),
            width_px: 2.0,
            dash: LineKind::Solid,
            points: vec![
                [-64.0, 2056.0],
                [1000.0, 2056.0],
                [3000.0, 2056.0],
                [4160.0, 2056.0],
            ],
        }],
        ColourMode::Day,
        PPM,
    );
    assert_eq!(runs(&c, 128), vec![(true, 256)]);
}

#[test]
fn line_is_clipped_to_the_tile() {
    // Width in screen pixels, as the builder gives it: 6 px wide.
    let c = draw(
        vec![DrawItem::Line {
            colour: colour("CHBLK"),
            width_px: 6.0,
            dash: LineKind::Solid,
            points: vec![[2048.0, -64.0], [2048.0, 4160.0]],
        }],
        ColourMode::Day,
        PPM,
    );
    let row = runs(&c, 0);
    assert_eq!(row, vec![(false, 125), (true, 6), (false, 125)]);
}

/// A symbol drawn at one atlas pixel per canvas pixel (`size_mm` from the
/// bitmap at one logical pixel a pixel), with an opaque Day pixel at its
/// pivot.
fn raster_symbol(atlas: &Pixmap) -> (u16, [u16; 4], [i16; 2]) {
    let s = lib()
        .symbols()
        .iter()
        .find(|s| {
            let [x, y, w, h] = s.atlas_rect;
            let [px_, py] = s.pivot;
            w >= 6
                && h >= 6
                && (s.size_mm[0] - f32::from(w) * RASTER_MM_PER_PX).abs() < 1e-4
                && (2..i16::try_from(w).unwrap() - 2).contains(&px_)
                && (2..i16::try_from(h).unwrap() - 2).contains(&py)
                && atlas
                    .pixel(u32::from(x) + px_ as u32, u32::from(y) + py as u32)
                    .is_some_and(|p| p.alpha() == 255)
                && atlas
                    .pixel(u32::from(x) + px_ as u32 + 1, u32::from(y) + py as u32)
                    .is_some_and(|p| p.alpha() == 0)
        })
        .expect("a raster symbol with an opaque pivot pixel");
    (s.id, s.atlas_rect, s.pivot)
}

#[test]
fn symbol_drawn_at_anchor() {
    let atlas = Pixmap::decode_png(lib().atlas_png(ColourMode::Day)).unwrap();
    let (id, [x, y, _, _], [pvx, pvy]) = raster_symbol(&atlas);
    let want = atlas
        .pixel(u32::from(x) + pvx as u32, u32::from(y) + pvy as u32)
        .unwrap();
    // Anchor at pixel (100, 60): its top-left corner, in tile units.
    let c = draw(
        vec![DrawItem::Symbol {
            id,
            at: [1600.0, 960.0],
            rotation_deg: 0.0,
            size: 1.0,
        }],
        ColourMode::Day,
        1.0 / RASTER_MM_PER_PX,
    );
    assert_eq!(c.pixel(100, 60).unwrap(), want);
    assert!(
        !painted(&c, 101, 60),
        "the transparent pixel right of the pivot"
    );
}

#[test]
fn symbol_rotation_is_clockwise() {
    let atlas = Pixmap::decode_png(lib().atlas_png(ColourMode::Day)).unwrap();
    let (id, _, _) = raster_symbol(&atlas);
    let ppm = 1.0 / RASTER_MM_PER_PX;
    let at = [2048.0, 2048.0];
    let upright = draw(
        vec![DrawItem::Symbol {
            id,
            at,
            rotation_deg: 0.0,
            size: 1.0,
        }],
        ColourMode::Day,
        ppm,
    );
    let turned = draw(
        vec![DrawItem::Symbol {
            id,
            at,
            rotation_deg: 90.0,
            size: 1.0,
        }],
        ColourMode::Day,
        ppm,
    );
    // Clockwise by 90° on screen (y down): (dx, dy) goes to (-dy, dx).
    // Pixel (128 + dx, 128 + dy) covers offsets dx..dx+1, so its image
    // covers -dy-1..-dy.
    let mut compared = 0;
    for dy in -20i32..20 {
        for dx in -20i32..20 {
            let a = upright.pixel((128 + dx) as u32, (128 + dy) as u32).unwrap();
            let b = turned
                .pixel((128 - dy - 1) as u32, (128 + dx) as u32)
                .unwrap();
            assert!(
                (i32::from(a.alpha()) - i32::from(b.alpha())).abs() <= 2,
                "offset {dx},{dy}: {a:?} vs {b:?}"
            );
            compared += usize::from(a.alpha() > 0);
        }
    }
    assert!(compared > 4, "the symbol drew some pixels");
}

#[test]
fn symbol_is_scaled_to_its_width_in_mm() {
    let s = lib().symbol("BCNGEN01").unwrap();
    let c = draw(
        vec![DrawItem::Symbol {
            id: s.id,
            at: [2048.0, 2048.0],
            rotation_deg: 0.0,
            size: 1.0,
        }],
        ColourMode::Day,
        PPM,
    );
    let cols: Vec<u32> = (0..256)
        .filter(|&x| (0..256).any(|y| painted(&c, x, y)))
        .collect();
    let width = (cols.last().unwrap() - cols[0] + 1) as f32;
    let want = s.size_mm[0] * PPM;
    assert!((width - want).abs() <= 2.0, "width {width}, want {want}");
}

/// The painted box of a symbol: x0, y0, x1, y1 of the painted pixels.
fn painted_box(c: &Pixmap) -> [u32; 4] {
    let mut b = [u32::MAX, u32::MAX, 0, 0];
    for y in 0..c.height() {
        for x in 0..c.width() {
            if painted(c, x, y) {
                b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
    }
    b
}

#[test]
fn a_smaller_symbol_is_smaller_and_stays_on_its_pivot() {
    let s = lib().symbol("BCNGEN01").unwrap();
    // A big pixel density, so the sizes are told apart exactly.
    let ppm = 4.0;
    let at = [2048.0, 2048.0];
    let draw_at = |size: f32| {
        draw(
            vec![DrawItem::Symbol {
                id: s.id,
                at,
                rotation_deg: 0.0,
                size,
            }],
            ColourMode::Day,
            ppm,
        )
    };
    let full = painted_box(&draw_at(1.0));
    let half = painted_box(&draw_at(0.5));
    let w = |b: [u32; 4]| f64::from(b[2] - b[0] + 1);
    let h = |b: [u32; 4]| f64::from(b[3] - b[1] + 1);
    assert!((w(half) / w(full) - 0.5).abs() < 0.08, "{full:?} {half:?}");
    assert!((h(half) / h(full) - 0.5).abs() < 0.08, "{full:?} {half:?}");
    // The pivot stays at the anchor (pixel 128, 128): the distance from it
    // to each edge of the painted box halves.
    let [pvx, pvy] = s.pivot.map(f64::from);
    let k = f64::from(s.size_mm[0]) * f64::from(ppm) / f64::from(s.atlas_rect[2]);
    for (b, size) in [(full, 1.0), (half, 0.5)] {
        let left = 128.0 - f64::from(b[0]);
        assert!(
            (left - pvx * k * size).abs() < 2.0,
            "left {left}, want {}",
            pvx * k * size
        );
        let top = 128.0 - f64::from(b[1]);
        assert!(
            (top - pvy * k * size).abs() < 2.0,
            "top {top}, want {}",
            pvy * k * size
        );
    }
}

#[test]
fn symbol_without_bitmap_draws_nothing() {
    let mut items: Vec<DrawItem> = lib()
        .symbols()
        .iter()
        .filter(|s| s.atlas_rect[2] == 0 || s.atlas_rect[3] == 0)
        .map(|s| DrawItem::Symbol {
            id: s.id,
            at: [2048.0, 2048.0],
            rotation_deg: 0.0,
            size: 1.0,
        })
        .collect();
    items.push(DrawItem::Symbol {
        id: u16::MAX,
        at: [2048.0, 2048.0],
        rotation_deg: 0.0,
        size: 1.0,
    });
    let c = draw(items, ColourMode::Day, PPM);
    assert!(c.pixels().iter().all(|p| p.alpha() == 0));
}

/// The draw list of one LIGHTS feature (red, no sectors) in the middle of
/// its zoom-16 tile, and the tile-unit anchor of the light.
fn light_list() -> (DrawList, [f32; 2]) {
    use dhruva_s57::{Feature, Geometry, PreparedCell, Prim, S57Cell};
    let ll = |lat, lon| LatLon { lat, lon };
    let probe = tile_at(ll(40.07, -73.95), 16);
    let at = dhruva_core::world_px_to_lonlat(
        f64::from(probe.x) * 256.0 + 128.0,
        f64::from(probe.y) * 256.0 + 128.0,
        16,
    );
    let b = |h: f64| dhruva_core::Bounds {
        south: at.lat - h,
        west: at.lon - h,
        north: at.lat + h,
        east: at.lon + h,
    };
    let light = Feature {
        class: "LIGHTS".into(),
        prim: Prim::Point,
        attrs: [("COLOUR", "3"), ("LITCHR", "2")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        geometry: Geometry::Point(at),
        bounds: b(0.0),
        scamin: None,
        strokes: None,
        area: None,
    };
    let h = 0.05;
    let ring = vec![
        ll(at.lat - h, at.lon - h),
        ll(at.lat + h, at.lon - h),
        ll(at.lat + h, at.lon + h),
        ll(at.lat - h, at.lon + h),
        ll(at.lat - h, at.lon - h),
    ];
    let cell = PreparedCell::new(S57Cell {
        name: "DH5HAND1".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: b(h),
        coverage: vec![ring],
        features: vec![light],
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    });
    let req = VectorRequest {
        tile: tile_at(at, 16),
        settings: S52Settings::default(),
        px_per_mm: PPM,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    let list = build_draw_list(&[&cell], &req, lib());
    let flare = lib().symbol("LIGHTS11").unwrap().id;
    let anchor = list
        .items
        .iter()
        .find_map(|i| match i {
            DrawItem::Symbol { id, at, .. } if *id == flare => Some(*at),
            _ => None,
        })
        .expect("a flare");
    (list, anchor)
}

#[test]
fn flare_points_as_charted() {
    // S-52 draws the flare at 135 degrees: from the light down and to the
    // right on screen.
    let (list, at) = light_list();
    let mut c = canvas();
    paint(&list, lib(), ColourMode::Day, PPM, &mut c);
    let (ax, ay) = (at[0] / 16.0, at[1] / 16.0);
    let mut lower_right = 0;
    let mut elsewhere = 0;
    for y in 0..256u32 {
        for x in 0..256u32 {
            let p = px(&c, x, y);
            // The flare's red (LITRD-like), not the light's other marks.
            if p[3] > 128 && p[0] > 150 && p[1] < 100 && p[2] < 100 {
                let (dx, dy) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                if dx > -1.0 && dy > -1.0 {
                    lower_right += 1;
                } else {
                    elsewhere += 1;
                }
            }
        }
    }
    assert!(lower_right > 50, "lower right {lower_right}");
    assert_eq!(elsewhere, 0, "red pixels outside the lower right");
}

#[test]
fn raster_symbol_size_matches_bitmap() {
    // OpenCPN draws a raster symbol from its own pixels (s52plib.cpp
    // 3276-3277); so does Dhruva, one bitmap pixel to one logical px.
    // The 22 px flare is 5.82 mm, not the 2.85 mm width of its vector.
    let s = lib().symbol("LIGHTS11").unwrap();
    for ppm in [PPM, 2.0 * PPM] {
        let c = draw(
            vec![DrawItem::Symbol {
                id: s.id,
                at: [1024.0, 1024.0],
                rotation_deg: 0.0,
                size: 1.0,
            }],
            ColourMode::Day,
            ppm,
        );
        // Ink width in the atlas, in bitmap pixels.
        let atlas = Pixmap::decode_png(lib().atlas_png(ColourMode::Day)).unwrap();
        let [x, y, w, h] = s.atlas_rect.map(u32::from);
        let cols: Vec<u32> = (0..w)
            .filter(|dx| (0..h).any(|dy| atlas.pixel(x + dx, y + dy).unwrap().alpha() > 0))
            .collect();
        let bitmap_px = (cols.last().unwrap() - cols[0] + 1) as f32;
        let (x0, _, x1, _) = ink(&c).unwrap();
        let drawn = (x1 - x0 + 1) as f32;
        let want = bitmap_px * RASTER_MM_PER_PX * ppm;
        // Bilinear filtering spreads each edge by up to half a scaled
        // bitmap pixel.
        let slack = 2.0 + RASTER_MM_PER_PX * ppm;
        assert!(
            (drawn - want).abs() <= slack,
            "drawn {drawn} px, want {want}"
        );
        // Not the old size from the 2.85 mm vector width.
        assert!(drawn > 1.5 * 2.85 * ppm, "drawn {drawn} px");
    }
}

#[test]
fn directional_symbol_follows_orient() {
    // TSSLPT51 is a tall arrow, pointing up. Turned 90 degrees (ORIENT
    // 90) it lies across: wider than tall, pointing right.
    let s = lib().symbol("TSSLPT51").unwrap();
    let paint_at = |r: f32| {
        draw(
            vec![DrawItem::Symbol {
                id: s.id,
                at: [2048.0, 2048.0],
                rotation_deg: r,
                size: 1.0,
            }],
            ColourMode::Day,
            PPM,
        )
    };
    let (x0, y0, x1, y1) = ink(&paint_at(0.0)).unwrap();
    assert!(y1 - y0 > x1 - x0, "upright is tall");
    let (x0, y0, x1, y1) = ink(&paint_at(90.0)).unwrap();
    assert!(x1 - x0 > y1 - y0, "turned is wide");
}

#[test]
fn clip_outs_union_without_seam() {
    // Two ClipOuts share an edge in the middle of a pixel column (x =
    // 100.5 px). Together they cut the whole column: no faint line.
    let edge = 100.5 * 16.0;
    let c = draw(
        vec![
            DrawItem::ClipOut {
                rings: vec![square(0.0, 0.0, edge, 4096.0)],
            },
            DrawItem::ClipOut {
                rings: vec![square(edge, 0.0, 4096.0, 4096.0)],
            },
            whole_tile(colour("DEPDW")),
        ],
        ColourMode::Day,
        PPM,
    );
    let worst = c.pixels().iter().map(|p| p.alpha()).max().unwrap();
    assert!(worst <= 2, "seam alpha {worst}");
}

/// Bounding box (x0, y0, x1, y1) of painted pixels, inclusive.
fn ink(c: &Pixmap) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in 0..c.height() {
        for x in 0..c.width() {
            if painted(c, x, y) {
                b = Some(match b {
                    None => (x, y, x, y),
                    Some((a, b_, c_, d)) => (a.min(x), b_.min(y), c_.max(x), d.max(y)),
                });
            }
        }
    }
    b
}

fn text(s: &str, hjust: u8, vjust: u8, offset_px: [f32; 2]) -> DrawItem {
    DrawItem::Text {
        text: s.into(),
        at: [2048.0, 2048.0],
        offset_px,
        size_px: 20.0,
        colour: colour("CHBLK"),
        hjust,
        vjust,
        important: false,
    }
}

#[test]
fn text_justification_puts_the_box_edge_on_the_anchor() {
    let ink_of = |h, v| {
        ink(&draw(
            vec![text("HxH", h, v, [0.0, 0.0])],
            ColourMode::Day,
            PPM,
        ))
        .unwrap()
    };
    // hjust 3 left: text starts at the anchor (x 128) and runs right.
    let (x0, ..) = ink_of(3, 2);
    assert!((127..=130).contains(&x0), "left {x0}");
    // hjust 2 right: text ends at the anchor.
    let (_, _, x1, _) = ink_of(2, 2);
    assert!((125..=128).contains(&x1), "right {x1}");
    // hjust 1 centre.
    let (x0, _, x1, _) = ink_of(1, 2);
    assert!(((x0 + x1) as i32 - 256).abs() <= 2, "centre {x0}..{x1}");
    // vjust 3 top: the box top (the ascent line) on the anchor, so the ink
    // is below it; vjust 1 bottom: the descent line, ink above it.
    let (_, y0, ..) = ink_of(3, 3);
    assert!((128..=134).contains(&y0), "top {y0}");
    let (_, _, _, y1) = ink_of(3, 1);
    assert!((118..=127).contains(&y1), "bottom {y1}");
    // vjust 2: centred, ink on both sides of the anchor.
    let (_, y0, _, y1) = ink_of(3, 2);
    assert!(y0 < 128 && y1 > 128, "middle {y0}..{y1}");
}

#[test]
fn text_offset_is_in_pixels_before_justification() {
    let base = ink(&draw(
        vec![text("Ab", 3, 3, [0.0, 0.0])],
        ColourMode::Day,
        PPM,
    ))
    .unwrap();
    let moved = ink(&draw(
        vec![text("Ab", 3, 3, [30.0, -40.0])],
        ColourMode::Day,
        PPM,
    ))
    .unwrap();
    assert_eq!(moved.0, base.0 + 30);
    assert_eq!(moved.1 + 40, base.1);
}

#[test]
fn text_size_is_the_em_size() {
    // A capital H is about 0.73 em high in DejaVu Sans.
    let (_, y0, _, y1) = ink(&draw(
        vec![text("H", 1, 2, [0.0, 0.0])],
        ColourMode::Day,
        PPM,
    ))
    .unwrap();
    let h = (y1 - y0 + 1) as f32;
    assert!((13.0..=16.0).contains(&h), "cap height {h} px at 20 px");
}

#[test]
fn text_runs_off_the_tile_edge_unclipped() {
    let mut c = canvas();
    let list = DrawList {
        items: vec![DrawItem::Text {
            text: "WWWWWWWW".into(),
            at: [4000.0, 2048.0],
            offset_px: [0.0, 0.0],
            size_px: 20.0,
            colour: colour("CHBLK"),
            hjust: 3,
            vjust: 2,
            important: false,
        }],
    };
    paint(&list, lib(), ColourMode::Day, PPM, &mut c);
    assert!(painted(&c, 255, 128) || painted(&c, 255, 125) || painted(&c, 255, 131));
}

#[test]
fn missing_glyph_draws_nothing() {
    let c = draw(
        vec![text("\u{e000}\u{10fffd}", 1, 2, [0.0, 0.0])],
        ColourMode::Day,
        PPM,
    );
    assert!(c.pixels().iter().all(|p| p.alpha() == 0));
    // A missing glyph takes no room: the others still draw.
    let c = draw(
        vec![text("A\u{e000}B", 1, 2, [0.0, 0.0])],
        ColourMode::Day,
        PPM,
    );
    assert!(ink(&c).is_some());
}

/// The draw list sample of `tests/drawlist.rs`.
fn sample() -> DrawList {
    DrawList {
        items: vec![
            DrawItem::Triangles {
                colour: 3,
                alpha: 128,
                vertices: vec![[0.0, 0.0], [1024.0, 0.5], [4095.75, 2048.0]],
            },
            DrawItem::Line {
                colour: 7,
                width_px: 1.5,
                dash: LineKind::Dash,
                points: vec![[0.5, 0.5], [100.25, 200.75], [4096.0, 4096.0]],
            },
            DrawItem::Symbol {
                id: 42,
                at: [2048.0, 1024.5],
                rotation_deg: 90.0,
                size: 1.0,
            },
            DrawItem::Text {
                text: "Île Ø".to_string(),
                at: [512.0, 256.0],
                offset_px: [-4.5, 8.0],
                size_px: 12.0,
                colour: 9,
                hjust: 1,
                vjust: 2,
                important: false,
            },
            DrawItem::ClipOut {
                rings: vec![
                    vec![[0.0, 0.0], [64.0, 0.0], [64.0, 64.0]],
                    vec![[128.0, 128.0], [192.0, 128.0], [192.0, 192.0]],
                ],
            },
            DrawItem::ClipReset,
        ],
    }
}

/// Pixels that look white: alpha of at least 32 (an anti-aliased fringe
/// below that adds under 13% to the screen, and its colour is lost to
/// rounding: premultiplied (1, 1, 1, 1) demultiplies to 255) and every
/// straight channel at 180 or more. Opaque white and half-transparent
/// white both count; a dark colour at any alpha does not.
fn white_pixels(c: &Pixmap) -> usize {
    c.pixels()
        .iter()
        .filter(|p| {
            let p = p.demultiply();
            p.alpha() >= 32 && p.red() >= 180 && p.green() >= 180 && p.blue() >= 180
        })
        .count()
}

/// Sets one premultiplied pixel.
fn set(c: &mut Pixmap, x: usize, y: usize, rgba: [u8; 4]) {
    let i = (y * 256 + x) * 4;
    c.data_mut()[i..i + 4].copy_from_slice(&rgba);
}

#[test]
fn night_dark_edge_pixels_are_not_white() {
    // Anti-aliased fringes of dark Night colours: alpha 1 to 8 with
    // premultiplied channels of 1 (what tiny-skia leaves), and a real
    // dark pixel. None is white.
    let mut c = canvas();
    for a in 1..=8u8 {
        set(&mut c, usize::from(a), 0, [1, 1, 1, a]);
    }
    set(&mut c, 20, 0, [52, 18, 52, 255]);
    assert_eq!(white_pixels(&c), 0);
    // Real white is counted: opaque, and semi-transparent over black.
    set(&mut c, 30, 0, [255, 255, 255, 255]);
    set(&mut c, 31, 0, [128, 128, 128, 128]);
    assert_eq!(white_pixels(&c), 2);
}

#[test]
fn night_tile_has_no_white_pixel() {
    let mut c = canvas();
    paint(&sample(), lib(), ColourMode::Night, PPM, &mut c);
    assert!(c.pixels().iter().any(|p| p.alpha() > 0));
    assert_eq!(white_pixels(&c), 0);

    // Every colour as an area, a line and a text, and every symbol, over
    // each other.
    let n = lib().colour_tokens().len() as u16;
    let mut items = Vec::new();
    for i in 0..n {
        let x = f32::from(i) * 4096.0 / f32::from(n);
        items.push(DrawItem::Triangles {
            colour: i,
            alpha: 200,
            vertices: vec![[x, 0.0], [x + 200.0, 0.0], [x, 4096.0]],
        });
        items.push(DrawItem::Line {
            colour: i,
            width_px: 3.0,
            dash: LineKind::Solid,
            points: vec![[0.0, x], [4096.0, 4096.0 - x]],
        });
        items.push(DrawItem::Text {
            text: "Wg8".into(),
            at: [x, x],
            offset_px: [0.0, 0.0],
            size_px: 16.0,
            colour: i,
            hjust: 1,
            vjust: 2,
            important: false,
        });
    }
    for (k, s) in lib().symbols().iter().enumerate() {
        items.push(DrawItem::Symbol {
            id: s.id,
            at: [
                (k % 40) as f32 * 100.0 + 50.0,
                (k / 40) as f32 * 160.0 + 50.0,
            ],
            rotation_deg: k as f32 * 7.0,
            size: 1.0,
        });
    }
    let mut c = canvas();
    paint(&DrawList { items }, lib(), ColourMode::Night, PPM, &mut c);
    assert_eq!(white_pixels(&c), 0);
}

#[test]
fn extreme_items_never_panic() {
    const BIG: f32 = 3.0e38;
    let far = [[-BIG, -BIG], [BIG, -BIG], [BIG, BIG], [-BIG, BIG]];
    let sym = lib().symbol("BOYLAT13").unwrap().id;
    let mut items = vec![
        DrawItem::Triangles {
            colour: 0,
            alpha: 255,
            vertices: vec![far[0], far[1], far[2]],
        },
        DrawItem::Triangles {
            colour: 0,
            alpha: 255,
            vertices: vec![[1.0, 1.0], [1.0, 1.0], [1.0, 1.0]],
        },
        DrawItem::Triangles {
            colour: 0,
            alpha: 0,
            vertices: vec![],
        },
        DrawItem::ClipOut {
            rings: vec![
                far.to_vec(),
                vec![],
                vec![[5.0, 5.0]],
                vec![[1.0, 1.0], [2.0, 2.0]],
            ],
        },
        DrawItem::ClipOut { rings: vec![] },
    ];
    for dash in [LineKind::Solid, LineKind::Dash, LineKind::Dot] {
        for width_px in [0.0, -1.0, 1.0, 1.0e-30, BIG] {
            for points in [
                vec![],
                vec![[10.0, 10.0]],
                vec![[10.0, 10.0], [10.0, 10.0]],
                vec![[-BIG, 2048.0], [BIG, 2048.0]],
                vec![[2048.0, 2048.0], [2048.0, BIG]],
                vec![[-1.0e9, -1.0e9], [1.0e9, 1.0e9]],
                far.to_vec(),
            ] {
                items.push(DrawItem::Line {
                    colour: u16::MAX,
                    width_px,
                    dash,
                    points,
                });
            }
        }
    }
    for at in [[BIG, BIG], [-BIG, 0.0], [2048.0, 2048.0], [1.0e9, -1.0e9]] {
        for rotation_deg in [0.0, 45.0, -BIG, BIG] {
            items.push(DrawItem::Symbol {
                id: sym,
                at,
                rotation_deg,
                size: 1.0,
            });
            items.push(DrawItem::Symbol {
                id: u16::MAX,
                at,
                rotation_deg,
                size: 1.0,
            });
        }
        for size_px in [0.0, -5.0, 1.0e-30, 12.0, 1.0e6, BIG] {
            for offset_px in [[0.0, 0.0], [BIG, -BIG], [-1.0e9, 1.0e9]] {
                items.push(DrawItem::Text {
                    text: "Ab\u{0}\u{e000}\u{301}\t\n ".into(),
                    at,
                    offset_px,
                    size_px,
                    colour: u16::MAX,
                    hjust: 0,
                    vjust: 255,
                    important: false,
                });
            }
        }
    }
    items.push(DrawItem::Text {
        text: String::new(),
        at: [0.0, 0.0],
        offset_px: [0.0, 0.0],
        size_px: 12.0,
        colour: 0,
        hjust: 1,
        vjust: 1,
        important: false,
    });
    items.push(DrawItem::ClipReset);
    items.push(DrawItem::ClipReset);
    let list = DrawList { items };
    // The list survives encode and decode, so `paint` sees what `decode`
    // accepts.
    let list = DrawList::decode(&list.encode()).unwrap();
    for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
        for ppm in [PPM, 0.0, -1.0, f32::NAN, f32::INFINITY, 1.0e-30, BIG] {
            for (w, h) in [(1, 1), (256, 256), (7, 300)] {
                let mut c = Pixmap::new(w, h).unwrap();
                paint(&list, lib(), mode, ppm, &mut c);
            }
        }
    }
}

#[test]
fn empty_list_paints_nothing() {
    let c = draw(vec![], ColourMode::Day, PPM);
    assert!(c.pixels().iter().all(|p| p.alpha() == 0));
}

// ---------------------------------------------------------------------------
// Real cells

fn tile_at(p: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(p, z);
    TileId {
        z,
        x: (x / 256.0).floor() as u32,
        y: (y / 256.0).floor() as u32,
    }
}

/// A symbol's name, from the names in `chartsymbols.xml`.
fn symbol_name(id: u16) -> String {
    let xml = include_str!("../data/chartsymbols.xml");
    xml.split("<name>")
        .skip(1)
        .filter_map(|s| s.split("</name>").next())
        .find(|n| lib().symbol(n).is_some_and(|s| s.id == id))
        .unwrap_or("?")
        .to_string()
}

/// The middle of a feature's bounds.
fn middle(f: &dhruva_s57::Feature) -> LatLon {
    LatLon {
        lat: (f.bounds.south + f.bounds.north) / 2.0,
        lon: (f.bounds.west + f.bounds.east) / 2.0,
    }
}

/// Builds and paints tiles of real cells (`DHRUVA_TEST_ENC` holds
/// `<CELL>/ENC_ROOT/<CELL>/<CELL>.000`), Day and Night, into
/// `target/paint-check/` for a person to look at: the densest tile at
/// zooms 13 to 16, and at zoom 16 the tile of the first beacon, buoy and
/// light. Night tiles must hold no white pixel. Prints build and paint
/// times (use `--release`); with `PAINT_DUMP` set, also each symbol and
/// text.
#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cells_paint_check() {
    let Ok(root) = std::env::var("DHRUVA_TEST_ENC") else {
        panic!("set DHRUVA_TEST_ENC to a folder of ENC cells");
    };
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/paint-check");
    std::fs::create_dir_all(&out).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let dump = std::env::var("PAINT_DUMP").is_ok();
    for name in ["US5NY1BE", "US5NY1DE"] {
        let path = std::path::Path::new(&root)
            .join(name)
            .join("ENC_ROOT")
            .join(name)
            .join(format!("{name}.000"));
        let cell = dhruva_s57::open_prepared(&path, cache.path()).unwrap();
        let mut tiles: Vec<(String, TileId)> = Vec::new();
        for z in 13..=16u8 {
            // The tile holding the most feature anchors.
            let mut counts: std::collections::HashMap<(u32, u32), usize> = Default::default();
            for f in &cell.cell.features {
                let t = tile_at(middle(f), z);
                *counts.entry((t.x, t.y)).or_default() += 1;
            }
            let (&(x, y), _) = counts.iter().max_by_key(|(k, v)| (**v, **k)).unwrap();
            tiles.push(("dense".into(), TileId { z, x, y }));
        }
        for prefix in ["BCN", "BOY", "LIGHTS"] {
            if let Some(f) = cell
                .cell
                .features
                .iter()
                .find(|f| f.class.starts_with(prefix))
            {
                tiles.push((f.class.to_lowercase(), tile_at(middle(f), 16)));
            }
        }
        for (tag, tile) in tiles {
            let TileId { z, x, y } = tile;
            let req = VectorRequest {
                tile,
                settings: S52Settings {
                    category: DisplayCategory::Other,
                    ..S52Settings::default()
                },
                px_per_mm: PPM,
                clip_out: Vec::new(),
                cell_scales: Vec::new(),
            };
            let start = std::time::Instant::now();
            let list = build_draw_list(&[&cell], &req, lib());
            let built = start.elapsed();
            if dump {
                println!("{name} {tag} z{z} {x}/{y}:");
                for i in &list.items {
                    match i {
                        DrawItem::Text { text, at, .. } => {
                            println!(
                                "  text {text:?} at {:.0},{:.0} px",
                                at[0] / 16.0,
                                at[1] / 16.0
                            )
                        }
                        DrawItem::Symbol {
                            id,
                            at,
                            rotation_deg,
                            ..
                        } => println!(
                            "  symbol {} at {:.0},{:.0} px, {rotation_deg} deg",
                            symbol_name(*id),
                            at[0] / 16.0,
                            at[1] / 16.0
                        ),
                        _ => {}
                    }
                }
            }
            for mode in [ColourMode::Day, ColourMode::Night] {
                let mut c = canvas();
                let start = std::time::Instant::now();
                paint(&list, lib(), mode, PPM, &mut c);
                let painted_in = start.elapsed();
                println!(
                    "{name} {tag} z{z} {x}/{y} {mode:?}: {} items, built in {:.1} ms, painted in {:.1} ms",
                    list.items.len(),
                    built.as_secs_f64() * 1000.0,
                    painted_in.as_secs_f64() * 1000.0
                );
                let file = out.join(format!("{name}-{tag}-z{z}-{x}-{y}-{mode:?}.png"));
                c.save_png(&file).unwrap();
                if mode == ColourMode::Night {
                    assert_eq!(white_pixels(&c), 0, "white in {}", file.display());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// HPGL line styles and patterns in every colour mode

/// A cell built by hand, covering `coverage`.
fn hand_cell(
    coverage: Vec<LatLon>,
    features: Vec<dhruva_s57::Feature>,
) -> dhruva_s57::PreparedCell {
    let b = |f: fn(&LatLon) -> f64, hi: bool| {
        let it = coverage.iter().map(f);
        if hi {
            it.fold(f64::MIN, f64::max)
        } else {
            it.fold(f64::MAX, f64::min)
        }
    };
    dhruva_s57::PreparedCell::new(dhruva_s57::S57Cell {
        name: "DH5HAND1".into(),
        edition: 1,
        update: 0,
        issue_date: String::new(),
        compilation_scale: 10_000,
        bounds: dhruva_core::Bounds {
            south: b(|p| p.lat, false),
            west: b(|p| p.lon, false),
            north: b(|p| p.lat, true),
            east: b(|p| p.lon, true),
        },
        coverage: vec![coverage],
        features,
        covers_nothing: false,
        update_issues: Vec::new(),
        source: dhruva_s57::CellSource::S57,
        areas: Vec::new(),
    })
}

fn feature(
    class: &str,
    geometry: dhruva_s57::Geometry,
    attrs: &[(&str, &str)],
) -> dhruva_s57::Feature {
    let (prim, points): (dhruva_s57::Prim, Vec<LatLon>) = match &geometry {
        dhruva_s57::Geometry::Line(l) => (dhruva_s57::Prim::Line, l.concat()),
        dhruva_s57::Geometry::Area(a) => (dhruva_s57::Prim::Area, a.concat()),
        _ => unreachable!("lines and areas only"),
    };
    let lat = points.iter().map(|p| p.lat);
    let lon = points.iter().map(|p| p.lon);
    dhruva_s57::Feature {
        class: class.to_string(),
        prim,
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        bounds: dhruva_core::Bounds {
            south: lat.clone().fold(f64::MAX, f64::min),
            north: lat.fold(f64::MIN, f64::max),
            west: lon.clone().fold(f64::MAX, f64::min),
            east: lon.fold(f64::MIN, f64::max),
        },
        geometry,
        scamin: None,
        strokes: None,
        area: None,
    }
}

/// A point of the tile, given in tile units.
fn at_units(t: TileId, x: f64, y: f64) -> LatLon {
    dhruva_core::world_px_to_lonlat(
        f64::from(t.x) * 256.0 + x / 16.0,
        f64::from(t.y) * 256.0 + y / 16.0,
        t.z,
    )
}

fn area_ring(t: TileId, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<LatLon> {
    let pts = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
    pts.iter().map(|p| at_units(t, p.0, p.1)).collect()
}

/// How many pixels of `c` are this exact straight RGB.
fn pixels_of(c: &Pixmap, rgb: [u8; 4]) -> usize {
    c.pixels()
        .iter()
        .filter(|p| {
            let p = p.demultiply();
            p.alpha() == 255 && [p.red(), p.green(), p.blue()] == [rgb[0], rgb[1], rgb[2]]
        })
        .count()
}

/// One z15 tile with a submarine cable (CBLSUB06, a complex line), a
/// dredged area (DRGARE, whose edge is a complex line) and a foul area
/// (OBSTRN CATOBS 6, the FOULAR01 bitmap pattern), painted in each mode.
#[test]
fn hpgl_lines_and_patterns_paint_in_every_mode() {
    use dhruva_s57::Geometry;
    let t = tile_at(
        LatLon {
            lat: 40.07,
            lon: -73.95,
        },
        15,
    );
    let cable = feature(
        "CBLSUB",
        Geometry::Line(vec![vec![
            at_units(t, 200.0, 600.0),
            at_units(t, 3900.0, 700.0),
        ]]),
        &[],
    );
    let dredged = feature(
        "DRGARE",
        Geometry::Area(vec![area_ring(t, 300.0, 1000.0, 1900.0, 2600.0)]),
        &[("DRVAL1", "5")],
    );
    let foul = feature(
        "OBSTRN",
        Geometry::Area(vec![area_ring(t, 2200.0, 1000.0, 3800.0, 2600.0)]),
        &[("WATLEV", "3"), ("CATOBS", "6")],
    );
    let cell = hand_cell(
        area_ring(t, -2000.0, -2000.0, 6000.0, 6000.0),
        vec![cable, dredged, foul],
    );
    let req = VectorRequest {
        tile: t,
        settings: S52Settings {
            category: DisplayCategory::Other,
            ..S52Settings::default()
        },
        px_per_mm: PPM,
        clip_out: Vec::new(),
        cell_scales: Vec::new(),
    };
    let list = build_draw_list(&[&cell], &req, lib());

    // The three features really use HPGL styles and patterns.
    let lib = lib();
    let cable_colour = &lib.line_style("CBLSUB06").unwrap().colours[0];
    let pattern = lib.pattern("FOULAR01").unwrap();
    let id = pattern.raster_symbol.expect("FOULAR01 is a bitmap pattern");
    let marks = list
        .items
        .iter()
        .filter(|i| matches!(i, DrawItem::PatternMark { id: s, .. } if *s == id))
        .count();
    assert!(marks >= 4, "{marks} FOULAR01 marks");
    let cable_lines = list
        .items
        .iter()
        .filter(|i| matches!(i, DrawItem::Line { colour: c, .. } if *c == colour(cable_colour)))
        .count();
    assert!(cable_lines > 4, "{cable_lines} cable strokes");

    let mut images = Vec::new();
    for mode in [ColourMode::Day, ColourMode::Dusk, ColourMode::Night] {
        let mut c = canvas();
        paint(&list, lib, mode, PPM, &mut c);
        assert!(c.pixels().iter().any(|p| p.alpha() > 0), "{mode:?} blank");
        // The cable's own colour is on the tile in each mode.
        assert!(
            pixels_of(&c, lib.colour(cable_colour, mode)) > 0,
            "{mode:?}: no {cable_colour} pixels"
        );
        images.push((mode, c));
    }
    // The dredged area (left) and the foul area (right) both paint ink in
    // every mode.
    for (mode, c) in &images {
        for (name, x0, x1) in [("dredged", 25, 115), ("foul", 140, 235)] {
            let ink = (x0..x1)
                .flat_map(|x| (65..160).map(move |y| (x, y)))
                .filter(|&(x, y)| painted(c, x, y))
                .count();
            assert!(ink > 200, "{mode:?}: {name} area has {ink} painted pixels");
        }
    }
    // Night is S-52 red on black: no white anywhere.
    let night = &images[2].1;
    assert_eq!(white_pixels(night), 0, "white in the Night tile");
    // The three modes differ from one another.
    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
        assert_ne!(
            images[a].1.data(),
            images[b].1.data(),
            "{:?} and {:?} paint alike",
            images[a].0,
            images[b].0
        );
    }
}
