// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Reading the GeoJSON of a [`ChartSet`](super::ChartSet).

use super::ChartSet;
use super::geom::{Member, Poly, Pt};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) struct RawChart {
    pub rank: i64,
    pub cover: Vec<Vec<Vec<Pt>>>,
}

pub(super) enum RawKind {
    Land,
    Depth(f64),
    Danger(f64),
}

pub(super) struct RawFeature {
    pub chart: usize,
    pub kind: RawKind,
    pub polys: Vec<Vec<Vec<Pt>>>,
    pub points: Vec<Pt>,
}

fn pt(v: &Value, what: &str) -> Result<Pt, String> {
    let a = v
        .as_array()
        .ok_or_else(|| format!("{what}: a position is not a list"))?;
    let (Some(lon), Some(lat)) = (
        a.first().and_then(Value::as_f64),
        a.get(1).and_then(Value::as_f64),
    ) else {
        return Err(format!("{what}: a position needs two numbers [lon, lat]"));
    };
    if !(-90.0..=90.0).contains(&lat) {
        return Err(format!("{what}: latitude {lat} is outside -90 to 90"));
    }
    if !(-540.0..=540.0).contains(&lon) {
        return Err(format!("{what}: longitude {lon} is out of range"));
    }
    Ok([lon, lat])
}

fn ring(v: &Value, what: &str) -> Result<Vec<Pt>, String> {
    let a = v
        .as_array()
        .ok_or_else(|| format!("{what}: a ring is not a list"))?;
    let r: Vec<Pt> = a.iter().map(|p| pt(p, what)).collect::<Result<_, _>>()?;
    if r.len() < 4 {
        return Err(format!(
            "{what}: a ring needs at least 4 positions (the first repeated last)"
        ));
    }
    Ok(r)
}

fn polygon(v: &Value, what: &str) -> Result<Vec<Vec<Pt>>, String> {
    let a = v
        .as_array()
        .ok_or_else(|| format!("{what}: a polygon is not a list of rings"))?;
    a.iter().map(|r| ring(r, what)).collect()
}

fn polygons(g: &Value, what: &str) -> Result<Vec<Vec<Vec<Pt>>>, String> {
    let ty = g.get("type").and_then(Value::as_str).unwrap_or("");
    let c = g.get("coordinates").unwrap_or(&Value::Null);
    match ty {
        "Polygon" => Ok(vec![polygon(c, what)?]),
        "MultiPolygon" => c
            .as_array()
            .ok_or_else(|| format!("{what}: bad MultiPolygon"))?
            .iter()
            .map(|p| polygon(p, what))
            .collect(),
        _ => Err(format!(
            "{what}: needs a Polygon or MultiPolygon, not {ty:?}"
        )),
    }
}

fn points(g: &Value, what: &str) -> Result<Vec<Pt>, String> {
    let ty = g.get("type").and_then(Value::as_str).unwrap_or("");
    let c = g.get("coordinates").unwrap_or(&Value::Null);
    match ty {
        "Point" => Ok(vec![pt(c, what)?]),
        "MultiPoint" => c
            .as_array()
            .ok_or_else(|| format!("{what}: bad MultiPoint"))?
            .iter()
            .map(|p| pt(p, what))
            .collect(),
        _ => Err(format!("{what}: needs a Point or MultiPoint, not {ty:?}")),
    }
}

impl ChartSet {
    /// Reads the GeoJSON described in the module notes. The error names the
    /// feature (by its place in the file) that is wrong.
    pub fn from_geojson(text: &str) -> Result<ChartSet, String> {
        let root: Value =
            serde_json::from_str(text).map_err(|e| format!("the chart file is not JSON: {e}"))?;
        let feats = root
            .get("features")
            .and_then(Value::as_array)
            .ok_or("the chart file needs a \"features\" list (a FeatureCollection)")?;
        let mut charts: Vec<RawChart> = Vec::new();
        let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
        let mut base: Vec<Vec<Vec<Vec<Pt>>>> = Vec::new();
        // Coverage first: other features name their chart.
        for (i, f) in feats.iter().enumerate() {
            let what = format!("feature {i}");
            let props = f.get("properties").unwrap_or(&Value::Null);
            let kind = props.get("kind").and_then(Value::as_str).unwrap_or("");
            let geom = f.get("geometry").unwrap_or(&Value::Null);
            match kind {
                "coverage" => {
                    let name = props
                        .get("chart")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("{what}: a coverage needs a \"chart\" name"))?;
                    let rank = props.get("finest").and_then(Value::as_i64).ok_or_else(|| {
                        format!("{what}: a coverage needs a whole number \"finest\"")
                    })?;
                    let polys = polygons(geom, &what)?;
                    let idx = *by_name.entry(name.to_string()).or_insert_with(|| {
                        charts.push(RawChart {
                            rank,
                            cover: Vec::new(),
                        });
                        charts.len() - 1
                    });
                    if charts[idx].rank != rank {
                        return Err(format!(
                            "{what}: chart {name:?} has \"finest\" {rank} here and {} elsewhere",
                            charts[idx].rank
                        ));
                    }
                    charts[idx].cover.extend(polys);
                }
                "base-land" => base.push(polygons(geom, &what)?),
                "land" | "depth-area" | "danger" => {}
                other => {
                    return Err(format!(
                        "{what}: unknown kind {other:?} (use coverage, land, depth-area, danger or base-land)"
                    ));
                }
            }
        }
        let mut raw: Vec<RawFeature> = Vec::new();
        for (i, f) in feats.iter().enumerate() {
            let what = format!("feature {i}");
            let props = f.get("properties").unwrap_or(&Value::Null);
            let kind = props.get("kind").and_then(Value::as_str).unwrap_or("");
            if !matches!(kind, "land" | "depth-area" | "danger") {
                continue;
            }
            let geom = f.get("geometry").unwrap_or(&Value::Null);
            let name = props
                .get("chart")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{what}: a {kind} needs a \"chart\" name"))?;
            let chart = *by_name.get(name).ok_or_else(|| {
                format!("{what}: chart {name:?} has no coverage polygon (add one with kind \"coverage\")")
            })?;
            let depth = || {
                props
                    .get("depth_m")
                    .and_then(Value::as_f64)
                    .filter(|d| d.is_finite())
                    .ok_or_else(|| format!("{what}: a {kind} needs a number \"depth_m\""))
            };
            raw.push(match kind {
                "land" => RawFeature {
                    chart,
                    kind: RawKind::Land,
                    polys: polygons(geom, &what)?,
                    points: Vec::new(),
                },
                "depth-area" => RawFeature {
                    chart,
                    kind: RawKind::Depth(depth()?),
                    polys: polygons(geom, &what)?,
                    points: Vec::new(),
                },
                _ => RawFeature {
                    chart,
                    kind: RawKind::Danger(depth()?),
                    polys: Vec::new(),
                    points: points(geom, &what)?,
                },
            });
        }
        Ok(ChartSet::build(charts, raw, base))
    }

    /// Builds the sets from parsed pieces. (Also used by the property test,
    /// which makes charts without going through text.)
    pub(super) fn build(
        charts: Vec<RawChart>,
        features: Vec<RawFeature>,
        base: Vec<Vec<Vec<Vec<Pt>>>>,
    ) -> ChartSet {
        let mut arena: Vec<Poly> = Vec::new();
        let mut add = |rings: &Vec<Vec<Pt>>| {
            arena.push(Poly::new(rings));
            arena.len() - 1
        };
        let cover: Vec<Vec<usize>> = charts
            .iter()
            .map(|c| c.cover.iter().map(&mut add).collect())
            .collect();
        let all_cover: Vec<usize> = cover.iter().flatten().copied().collect();
        // Polygons of charts finer than chart `c`.
        let finer: Vec<Vec<usize>> = (0..charts.len())
            .map(|c| {
                (0..charts.len())
                    .filter(|&d| charts[d].rank > charts[c].rank)
                    .flat_map(|d| cover[d].iter().copied())
                    .collect()
            })
            .collect();
        let mut land = Vec::new();
        let mut depth = Vec::new();
        let mut dangers = Vec::new();
        let mut members: Vec<(usize, &RawFeature, Vec<usize>)> = Vec::new();
        for f in &features {
            let ids: Vec<usize> = f.polys.iter().map(&mut add).collect();
            members.push((f.chart, f, ids));
        }
        let arena_ref = &arena;
        for (c, f, ids) in members {
            let inter = vec![cover[c].clone()];
            let excl = finer[c].clone();
            match f.kind {
                RawKind::Land => {
                    land.push(Member::build(arena_ref, Some(ids), None, inter, excl, 0.0))
                }
                RawKind::Depth(d) => {
                    depth.push(Member::build(arena_ref, Some(ids), None, inter, excl, d))
                }
                RawKind::Danger(d) => {
                    for p in &f.points {
                        let m = Member::build(
                            arena_ref,
                            None,
                            Some(*p),
                            inter.clone(),
                            excl.clone(),
                            d,
                        );
                        if d <= 0.0 {
                            land.push(m);
                        } else {
                            dangers.push(m);
                        }
                    }
                }
            }
        }
        // Base-map land: its polygons go in the arena after the rest.
        let mut base_members = Vec::new();
        let mut base_ids: Vec<Vec<usize>> = Vec::new();
        for g in &base {
            let ids: Vec<usize> = g
                .iter()
                .map(|p| {
                    arena.push(Poly::new(p));
                    arena.len() - 1
                })
                .collect();
            base_ids.push(ids);
        }
        for ids in base_ids {
            base_members.push(Member::build(
                &arena,
                Some(ids),
                None,
                Vec::new(),
                all_cover.clone(),
                0.0,
            ));
        }
        let unknown = Member::build(&arena, None, None, Vec::new(), all_cover.clone(), 0.0);
        let covered = Member::build(&arena, Some(all_cover), None, Vec::new(), Vec::new(), 0.0);
        ChartSet {
            arena,
            land,
            depth,
            dangers,
            base: base_members,
            unknown,
            covered,
            safety_depth_m: 10.0,
        }
    }

    /// True if no coverage polygon was given at all.
    pub fn is_empty(&self) -> bool {
        self.covered.f.as_ref().is_none_or(Vec::is_empty)
    }
}
