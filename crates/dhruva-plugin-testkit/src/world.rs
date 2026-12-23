// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The fake `nav`, `routes` and `settings` the plugin reads: what the test
//! put there, answered by the same rules as the engine's (permissions,
//! bounds, order).

use crate::geo::distance_nm;
use dhruva_plugin_protocol::{
    ActiveRoute, FixData, FollowStatus, HostError, LatLon, MarkData, Reply, RouteData,
    RouteSummary, TrackData, TrackInfo,
};

/// Everything the fake engine knows about the boat and its saved data.
#[derive(Debug, Clone, Default)]
pub struct World {
    pub fix: Option<FixData>,
    /// Magnetic variation, degrees, east positive.
    pub variation_deg: f64,
    pub routes: Vec<(String, RouteData)>,
    pub marks: Vec<MarkData>,
    pub tracks: Vec<(String, TrackData)>,
    /// The active route (an id from `routes`) and how the boat follows it.
    pub active: Option<(String, Option<FollowStatus>)>,
}

pub fn route_length_nm(points: &[LatLon]) -> f64 {
    points
        .windows(2)
        .map(|w| distance_nm((w[0].lat_deg, w[0].lon_deg), (w[1].lat_deg, w[1].lon_deg)))
        .sum()
}

/// At most `max` of the items, evenly spread, the first and last kept.
pub fn thin<T: Clone>(v: &[T], max: usize) -> Vec<T> {
    if v.len() <= max || max == 0 {
        return if max == 0 { Vec::new() } else { v.to_vec() };
    }
    if max == 1 {
        return vec![v[0].clone()];
    }
    (0..max)
        .map(|i| v[i * (v.len() - 1) / (max - 1)].clone())
        .collect()
}

fn in_box(p: &LatLon, s: f64, w: f64, n: f64, e: f64) -> bool {
    let lon_ok = if w <= e {
        p.lon_deg >= w && p.lon_deg <= e
    } else {
        p.lon_deg >= w || p.lon_deg <= e
    };
    p.lat_deg >= s && p.lat_deg <= n && lon_ok
}

impl World {
    pub fn read_routes(&self) -> Reply {
        Reply::Routes(
            self.routes
                .iter()
                .map(|(id, r)| RouteSummary {
                    id: id.clone(),
                    name: r.name.clone(),
                    length_nm: route_length_nm(&r.points),
                })
                .collect(),
        )
    }

    pub fn read_route(&self, id: &str) -> Reply {
        Reply::Route(
            self.routes
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, r)| r.clone()),
        )
    }

    pub fn read_marks_in_box(&self, s: f64, w: f64, n: f64, e: f64, max: u16) -> Reply {
        let width = if w <= e { e - w } else { e + 360.0 - w };
        let centre = ((s + n) / 2.0, crate::geo::wrap_lon(w + width / 2.0));
        let mut found: Vec<(f64, &MarkData)> = self
            .marks
            .iter()
            .filter(|m| in_box(&m.at, s, w, n, e))
            .map(|m| (distance_nm(centre, (m.at.lat_deg, m.at.lon_deg)), m))
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let cap = usize::from(max).min(dhruva_plugin_protocol::MAX_MARKS_IN_BOX);
        Reply::Marks(
            found
                .into_iter()
                .take(cap)
                .map(|(_, m)| m.clone())
                .collect(),
        )
    }

    pub fn read_mark(&self, id: &str) -> Reply {
        Reply::Mark(self.marks.iter().find(|m| m.id == id).cloned())
    }

    pub fn read_tracks(&self, page: u32, page_size: u16) -> Reply {
        let size = usize::from(page_size.max(1));
        let items = self
            .tracks
            .iter()
            .skip(page as usize * size)
            .take(size)
            .map(|(id, t)| TrackInfo {
                id: id.clone(),
                name: t.name.clone(),
                points: t.points.len() as u32,
                length_nm: route_length_nm(&t.points.iter().map(|p| p.1).collect::<Vec<_>>()),
            })
            .collect();
        Reply::Tracks {
            items,
            total: self.tracks.len() as u32,
        }
    }

    pub fn read_track(
        &self,
        id: &str,
        from: Option<i64>,
        to: Option<i64>,
        max_points: u32,
    ) -> Result<Reply, HostError> {
        let Some((_, t)) = self.tracks.iter().find(|(i, _)| i == id) else {
            return Err(HostError::InvalidInput(format!("no track {id:?}")));
        };
        let inside: Vec<(i64, LatLon)> = t
            .points
            .iter()
            .filter(|(ms, _)| from.is_none_or(|f| *ms >= f) && to.is_none_or(|x| *ms <= x))
            .copied()
            .collect();
        let cap = (max_points as usize).min(dhruva_plugin_protocol::MAX_READ_POINTS);
        Ok(Reply::Track(TrackData {
            name: t.name.clone(),
            points: thin(&inside, cap),
        }))
    }

    pub fn read_active(&self, max_points: u32, may_see_follow: bool) -> Reply {
        let found = self.active.as_ref().and_then(|(id, follow)| {
            self.routes
                .iter()
                .find(|(i, _)| i == id)
                .map(|(i, r)| (i, r, follow))
        });
        let Some((id, r, follow)) = found else {
            return Reply::Active {
                route: None,
                points: Vec::new(),
                follow: None,
            };
        };
        let cap = (max_points as usize).min(dhruva_plugin_protocol::MAX_READ_POINTS);
        Reply::Active {
            route: Some(ActiveRoute {
                id: id.clone(),
                name: r.name.clone(),
                legs: r.points.len().saturating_sub(1) as u32,
                length_nm: route_length_nm(&r.points),
            }),
            points: thin(&r.points, cap),
            follow: if may_see_follow { follow.clone() } else { None },
        }
    }
}
