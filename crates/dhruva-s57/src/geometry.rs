// SPDX-License-Identifier: GPL-3.0-or-later

//! Building lines and area rings from S-57 edges (chain-node topology).
//!
//! Rings come out closed (last point = first). Exterior rings run
//! clockwise and holes counter-clockwise (the S-57 convention), whatever
//! the data said.

use crate::{EdgeSpan, StrokePart};
use dhruva_core::{Bounds, LatLon};
use std::collections::HashMap;

/// A connected node's record id.
pub(crate) type NodeId = u32;

/// One edge as a feature uses it.
pub(crate) struct UsedEdge<'a> {
    /// The edge's VE record id.
    pub id: u32,
    /// Another line or area feature of the cell uses this edge too.
    pub shared: bool,
    /// Begin and end node as stored (before `reversed`).
    pub begin: NodeId,
    pub end: NodeId,
    /// Every point, begin node to end node.
    pub points: &'a [LatLon],
    /// ORNT 2: the feature runs along the edge from end to begin.
    pub reversed: bool,
    /// USAG 2: part of an interior boundary (a hole).
    pub interior: bool,
    /// Drawn by line instructions: false for an area's cell-limit (USAG 3)
    /// and masked (MASK 1) edges.
    pub stroked: bool,
    /// The edge's QUAPOS (ATTV).
    pub quapos: Option<u8>,
}

impl UsedEdge<'_> {
    fn start(&self, flip: bool) -> NodeId {
        if self.reversed != flip {
            self.end
        } else {
            self.begin
        }
    }

    fn finish(&self, flip: bool) -> NodeId {
        if self.reversed != flip {
            self.begin
        } else {
            self.end
        }
    }

    /// Append the edge's points in feature order, skipping the first point
    /// when `out` already ends at the shared node.
    fn append(&self, flip: bool, out: &mut Vec<LatLon>) {
        let skip = usize::from(!out.is_empty());
        if self.reversed != flip {
            out.extend(self.points.iter().rev().skip(skip));
        } else {
            out.extend(self.points.iter().skip(skip));
        }
    }
}

/// Line parts: consecutive edges join while one ends where the next begins.
pub(crate) fn lines(edges: &[UsedEdge]) -> Vec<Vec<LatLon>> {
    let mut parts: Vec<Vec<LatLon>> = Vec::new();
    let mut last: Option<NodeId> = None;
    for e in edges {
        if last != Some(e.start(false)) {
            parts.push(Vec::new());
        }
        if let Some(part) = parts.last_mut() {
            e.append(false, part);
        }
        last = Some(e.finish(false));
    }
    parts.retain(|p| p.len() >= 2);
    parts
}

/// The parts line instructions stroke: the edges that are stroked, in
/// feature order, joined while one ends where the next begins and both
/// have the same QUAPOS.
pub(crate) fn strokes(edges: &[UsedEdge]) -> Vec<StrokePart> {
    let mut parts: Vec<StrokePart> = Vec::new();
    let mut last: Option<NodeId> = None;
    for e in edges {
        if !e.stroked {
            last = None;
            continue;
        }
        let joins =
            last == Some(e.start(false)) && parts.last().is_some_and(|p| p.quapos == e.quapos);
        if !joins {
            parts.push(StrokePart {
                points: Vec::new(),
                quapos: e.quapos,
                shared: Vec::new(),
            });
        }
        if let Some(part) = parts.last_mut() {
            // The edge starts on the part's last point, if it has one.
            let first = part.points.len().saturating_sub(1);
            e.append(false, &mut part.points);
            let last = part.points.len().saturating_sub(1);
            if e.shared && last > first {
                part.shared.push(EdgeSpan {
                    id: e.id,
                    first: first as u32,
                    last: last as u32,
                });
            }
        }
        last = Some(e.finish(false));
    }
    parts.retain(|p| p.points.len() >= 2);
    parts
}

/// One closed ring and whether it is an exterior boundary.
pub(crate) struct Ring {
    pub exterior: bool,
    pub points: Vec<LatLon>,
}

/// Assemble edges into closed rings by their nodes. Exterior rings come
/// first, largest first, then the holes.
pub(crate) fn rings(edges: &[UsedEdge]) -> Vec<Ring> {
    let mut by_start: HashMap<NodeId, Vec<usize>> = HashMap::new();
    let mut by_finish: HashMap<NodeId, Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        by_start.entry(e.start(false)).or_default().push(i);
        by_finish.entry(e.finish(false)).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut out = Vec::new();
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let interior = edges[first].interior;
        let start = edges[first].start(false);
        let mut points = Vec::new();
        edges[first].append(false, &mut points);
        let mut all_interior = interior;
        let mut at = edges[first].finish(false);
        while at != start {
            // An unused edge leaving this node: one of the same kind
            // (exterior or hole) first, then any; an edge that arrives here
            // is taken backwards as a last resort (bad ORNT).
            let pick = |map: &HashMap<NodeId, Vec<usize>>, same_kind: bool| {
                map.get(&at).and_then(|v| {
                    v.iter()
                        .copied()
                        .find(|&j| !used[j] && (!same_kind || edges[j].interior == interior))
                })
            };
            let next = pick(&by_start, true)
                .or_else(|| pick(&by_start, false))
                .map(|j| (j, false))
                .or_else(|| pick(&by_finish, false).map(|j| (j, true)));
            let Some((j, flip)) = next else { break };
            used[j] = true;
            all_interior &= edges[j].interior;
            edges[j].append(flip, &mut points);
            at = edges[j].finish(flip);
        }
        if points.len() < 3 {
            continue;
        }
        if points.first() != points.last() {
            points.push(points[0]);
        }
        let area = signed_area(&points);
        let exterior = !all_interior;
        // Exterior clockwise (negative area), holes counter-clockwise.
        if (exterior && area > 0.0) || (!exterior && area < 0.0) {
            points.reverse();
        }
        out.push((area.abs(), Ring { exterior, points }));
    }
    out.sort_by(|a, b| b.1.exterior.cmp(&a.1.exterior).then(b.0.total_cmp(&a.0)));
    out.into_iter().map(|(_, r)| r).collect()
}

/// Longitude `lon` moved by whole turns to within 180° of `prev`.
fn unwrap_lon(prev: f64, lon: f64) -> f64 {
    let d = lon - prev;
    if d > 180.0 {
        lon - 360.0
    } else if d < -180.0 {
        lon + 360.0
    } else {
        lon
    }
}

/// Twice the signed area with lon as x and lat as y: negative when the
/// ring runs clockwise. Copes with rings that cross 180°.
pub(crate) fn signed_area(ring: &[LatLon]) -> f64 {
    let Some(first) = ring.first() else {
        return 0.0;
    };
    let mut prev = first.lon;
    let mut sum = 0.0;
    for w in ring.windows(2) {
        let x0 = prev;
        let x1 = unwrap_lon(x0, w[1].lon);
        sum += x0 * w[1].lat - x1 * w[0].lat;
        prev = x1;
    }
    sum
}

/// The box around a run of nearby points. Longitudes are followed from
/// point to point, so a run crossing 180° gives `west > east`.
pub(crate) fn bounds<'a>(points: impl IntoIterator<Item = &'a LatLon>) -> Option<Bounds> {
    let mut it = points.into_iter();
    let first = it.next()?;
    let (mut south, mut north) = (first.lat, first.lat);
    let (mut west, mut east, mut prev) = (first.lon, first.lon, first.lon);
    for p in it {
        let lon = unwrap_lon(prev, p.lon);
        south = south.min(p.lat);
        north = north.max(p.lat);
        west = west.min(lon);
        east = east.max(lon);
        prev = lon;
    }
    if east - west >= 360.0 {
        return Some(Bounds {
            south,
            west: -180.0,
            north,
            east: 180.0,
        });
    }
    let wrap = |l: f64| {
        if l < -180.0 {
            l + 360.0
        } else if l > 180.0 {
            l - 360.0
        } else {
            l
        }
    };
    Some(Bounds {
        south,
        west: wrap(west),
        north,
        east: wrap(east),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }

    #[test]
    fn bounds_across_180() {
        let pts = [ll(-17.0, 179.5), ll(-17.5, -179.5), ll(-18.0, 179.8)];
        let b = bounds(&pts).unwrap();
        assert_eq!((b.west, b.east), (179.5, -179.5));
    }

    fn edge(begin: NodeId, end: NodeId, points: &[LatLon]) -> UsedEdge<'_> {
        UsedEdge {
            id: begin,
            shared: false,
            begin,
            end,
            points,
            reversed: false,
            interior: false,
            stroked: true,
            quapos: None,
        }
    }

    #[test]
    fn ring_chains_out_of_order_edges() {
        // A triangle a->b, c->a, b->c listed out of order.
        let ab = [ll(0.0, 0.0), ll(1.0, 0.0)];
        let ca = [ll(1.0, 1.0), ll(0.0, 0.0)];
        let bc = [ll(1.0, 0.0), ll(1.0, 1.0)];
        let r = rings(&[edge(1, 2, &ab), edge(3, 1, &ca), edge(2, 3, &bc)]);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].points.len(), 4);
        assert!(signed_area(&r[0].points) < 0.0);
    }

    #[test]
    fn shared_spans_follow_the_part() {
        // a->b->c (two points each) then c->d reversed (three points),
        // edges 1 and 3 shared.
        let (a, b, c, m, d) = (
            ll(0.0, 0.0),
            ll(1.0, 0.0),
            ll(2.0, 0.0),
            ll(2.5, 0.5),
            ll(3.0, 0.0),
        );
        let (ab, bc, dc) = ([a, b], [b, c], [d, m, c]);
        let mut e1 = edge(1, 2, &ab);
        e1.shared = true;
        let e2 = edge(2, 3, &bc);
        let mut e3 = edge(4, 3, &dc);
        e3.id = 3;
        e3.reversed = true;
        e3.shared = true;
        let parts = strokes(&[e1, e2, e3]);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].points, [a, b, c, m, d]);
        assert_eq!(
            parts[0].shared,
            [
                EdgeSpan {
                    id: 1,
                    first: 0,
                    last: 1
                },
                EdgeSpan {
                    id: 3,
                    first: 2,
                    last: 4
                }
            ]
        );
    }
}
