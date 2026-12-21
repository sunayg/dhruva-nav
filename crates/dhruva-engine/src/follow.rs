// SPDX-License-Identifier: GPL-3.0-or-later

use crate::model::{Route, Waypoint};
use crate::position::PositionFix;
use crate::variation::Variation;
use chrono::{DateTime, Duration, Utc};
use dhruva_core::{LatLon, along_track_nm, bearing_deg, cross_track_nm, distance_nm};
use serde::{Deserialize, Serialize};

/// Default arrival radius in nautical miles.
pub const DEFAULT_ARRIVAL_RADIUS_NM: f64 = 0.05;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowStatus {
    pub next_index: usize,
    pub next_name: String,
    pub dtw_nm: f64,
    pub btw_deg: f64,
    /// Positive when the boat is right of the leg.
    pub xte_nm: f64,
    pub eta: Option<DateTime<Utc>>,
    pub finished: bool,
    /// Variation at the boat. Set by the engine, not the follower; not saved.
    #[serde(skip)]
    pub var: Option<Variation>,
}

#[derive(Debug, Clone)]
pub struct RouteFollower {
    route: Route,
    arrival_radius_nm: f64,
    next: usize,
    /// Start of the leg to `next`: the first fix for leg 0, else the previous waypoint.
    leg_start: Option<LatLon>,
    finished: bool,
}

impl RouteFollower {
    pub fn new(route: Route, arrival_radius_nm: f64) -> Self {
        let finished = route.points.is_empty();
        Self {
            route,
            arrival_radius_nm,
            next: 0,
            leg_start: None,
            finished,
        }
    }

    /// Id of the route being followed.
    pub fn route_id(&self) -> uuid::Uuid {
        self.route.id
    }

    /// Name of the route being followed.
    pub fn route_name(&self) -> &str {
        &self.route.name
    }

    pub fn update(&mut self, fix: &PositionFix) -> FollowStatus {
        let pos = fix.pos;
        let n = self.route.points.len();
        if n == 0 {
            return FollowStatus {
                next_index: 0,
                next_name: String::new(),
                dtw_nm: 0.0,
                btw_deg: 0.0,
                xte_nm: 0.0,
                eta: None,
                finished: true,
                var: None,
            };
        }
        let mut leg_start = *self.leg_start.get_or_insert(pos);

        while !self.finished {
            let target = self.route.points[self.next].pos;
            let leg_len = distance_nm(leg_start, target);
            let arrived = distance_nm(pos, target) <= self.arrival_radius_nm
                || (leg_len > 1e-9 && along_track_nm(leg_start, target, pos) > leg_len);
            if !arrived {
                break;
            }
            if self.next + 1 >= n {
                self.finished = true;
            } else {
                leg_start = target;
                self.next += 1;
            }
        }
        self.leg_start = Some(leg_start);

        let wp: &Waypoint = &self.route.points[self.next];
        let dtw_nm = distance_nm(pos, wp.pos);
        let btw_deg = bearing_deg(pos, wp.pos);
        let xte_nm = if distance_nm(leg_start, wp.pos) > 1e-9 {
            cross_track_nm(leg_start, wp.pos, pos)
        } else {
            0.0
        };
        let eta = match fix.sog_kn {
            Some(sog) if sog > 0.1 && !self.finished => {
                let ms = (dtw_nm / sog * 3_600_000.0).round() as i64;
                Some(fix.time + Duration::milliseconds(ms))
            }
            _ => None,
        };
        FollowStatus {
            next_index: self.next,
            next_name: wp.name.clone(),
            dtw_nm,
            btw_deg,
            xte_nm,
            eta,
            finished: self.finished,
            var: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::FixSource;
    use chrono::{Duration, TimeZone};
    use dhruva_core::{LatLon, destination};
    use uuid::Uuid;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 19, 12, 0, 0).unwrap()
    }
    fn wp(name: &str, pos: LatLon) -> Waypoint {
        Waypoint {
            id: Uuid::new_v4(),
            name: name.into(),
            pos,
            sym: None,
            note: None,
            created: None,
        }
    }
    fn route(pts: &[(&str, LatLon)]) -> Route {
        Route {
            id: Uuid::new_v4(),
            name: "r".into(),
            points: pts.iter().map(|(n, p)| wp(n, *p)).collect(),
        }
    }
    fn fix(pos: LatLon, sog: Option<f64>) -> PositionFix {
        PositionFix {
            pos,
            sog_kn: sog,
            cog_deg: None,
            accuracy_m: Some(5.0),
            time: t0(),
            source: FixSource::Simulator,
        }
    }
    const O: LatLon = LatLon {
        lat: 10.0,
        lon: 70.0,
    };
    fn north(nm: f64) -> LatLon {
        destination(O, 0.0, nm)
    }

    #[test]
    fn follower_advances_inside_radius() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        let s = f.update(&fix(O, Some(5.0)));
        assert_eq!((s.next_index, s.next_name.as_str()), (0, "A"));
        assert!((s.dtw_nm - 1.0).abs() < 0.001);
        let s = f.update(&fix(north(0.97), Some(5.0)));
        assert_eq!((s.next_index, s.next_name.as_str()), (1, "B"));
        assert!(!s.finished);
    }

    #[test]
    fn follower_does_not_advance_outside_radius() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)));
        assert_eq!(f.update(&fix(north(0.9), Some(5.0))).next_index, 0);
    }

    #[test]
    fn follower_advances_when_passed_abeam() {
        // Leg O -> A (1 nm north). Boat passes 0.2 nm east of A, outside the radius.
        let a = north(1.0);
        let mut f = RouteFollower::new(route(&[("A", a), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)));
        let abeam = destination(north(0.5), 90.0, 0.2);
        assert_eq!(f.update(&fix(abeam, Some(5.0))).next_index, 0);
        let beyond = destination(north(1.1), 90.0, 0.2);
        assert_eq!(f.update(&fix(beyond, Some(5.0))).next_index, 1);
    }

    #[test]
    fn follower_finishes_at_last_point() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)));
        f.update(&fix(north(1.0), Some(5.0)));
        let s = f.update(&fix(north(2.0), Some(5.0)));
        assert!(s.finished);
        assert_eq!(s.next_index, 1);
        assert_eq!(s.eta, None);
        // Stays finished, even if the boat drifts away.
        assert!(f.update(&fix(north(1.5), Some(5.0))).finished);
    }

    #[test]
    fn xte_sign_matches_side() {
        let mut f = RouteFollower::new(route(&[("A", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)));
        // Heading north, east is starboard (right): positive.
        let right = f.update(&fix(destination(north(1.0), 90.0, 0.1), Some(5.0)));
        assert!((right.xte_nm - 0.1).abs() < 0.001, "{}", right.xte_nm);
        let left = f.update(&fix(destination(north(1.0), 270.0, 0.1), Some(5.0)));
        assert!((left.xte_nm + 0.1).abs() < 0.001, "{}", left.xte_nm);
    }

    #[test]
    fn eta_none_when_stopped() {
        let mut f = RouteFollower::new(route(&[("A", north(3.0))]), 0.05);
        assert_eq!(f.update(&fix(O, Some(0.05))).eta, None);
        assert_eq!(f.update(&fix(O, None)).eta, None);
        let s = f.update(&fix(O, Some(6.0)));
        assert_eq!(s.eta, Some(t0() + Duration::minutes(30)));
    }

    #[test]
    fn empty_route_is_finished_immediately() {
        let mut f = RouteFollower::new(route(&[]), 0.05);
        let s = f.update(&fix(O, Some(5.0)));
        assert!(s.finished);
        assert_eq!((s.next_index, s.next_name.as_str(), s.eta), (0, "", None));
        assert!(s.dtw_nm == 0.0 && s.btw_deg == 0.0 && s.xte_nm == 0.0);
    }

    #[test]
    fn single_point_route_finishes_on_arrival() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0))]), 0.05);
        assert!(!f.update(&fix(O, Some(5.0))).finished);
        assert!(f.update(&fix(north(1.0), Some(5.0))).finished);
    }

    #[test]
    fn duplicate_consecutive_waypoints_do_not_stall_or_nan() {
        let mut f = RouteFollower::new(
            route(&[("A", north(1.0)), ("A2", north(1.0)), ("B", north(2.0))]),
            0.05,
        );
        f.update(&fix(O, Some(5.0)));
        let s = f.update(&fix(north(1.0), Some(5.0)));
        assert_eq!(s.next_index, 2);
        assert!(s.dtw_nm.is_finite() && s.btw_deg.is_finite() && s.xte_nm.is_finite());
        // Boat starting exactly on a zero-length first leg.
        let mut g = RouteFollower::new(route(&[("A", O), ("B", north(1.0))]), 0.05);
        let s = g.update(&fix(O, Some(5.0)));
        assert_eq!(s.next_index, 1);
        assert!(s.xte_nm.is_finite());
    }
}
