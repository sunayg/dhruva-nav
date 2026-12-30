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

/// What is kept in the safety file (`follow`, `follow_suspended`) so
/// following survives a restart. A copy of the route: editing or deleting
/// the route later changes nothing here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedFollow {
    pub version: u32,
    pub route: Route,
    pub arrival_radius_nm: f64,
    pub next: usize,
    pub leg_start: Option<LatLon>,
    pub finished: bool,
}

const SAVED_FOLLOW_VERSION: u32 = 1;

fn valid_pos(p: LatLon) -> bool {
    p.lat.is_finite() && p.lon.is_finite() && p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0
}

impl RouteFollower {
    /// The state to keep in the safety file.
    pub(crate) fn saved(&self) -> SavedFollow {
        SavedFollow {
            version: SAVED_FOLLOW_VERSION,
            route: self.route.clone(),
            arrival_radius_nm: self.arrival_radius_nm,
            next: self.next,
            leg_start: self.leg_start,
            finished: self.finished,
        }
    }

    /// `None` unless the version is 1, every position is valid, the radius
    /// is finite and positive, and `next` points at a waypoint (it never
    /// reaches the end: the last waypoint is `len - 1`, and an empty route
    /// has `next` 0).
    pub(crate) fn from_saved(s: SavedFollow) -> Option<RouteFollower> {
        let n = s.route.points.len();
        let ok = s.version == SAVED_FOLLOW_VERSION
            && s.arrival_radius_nm.is_finite()
            && s.arrival_radius_nm > 0.0
            && s.route.points.iter().all(|p| valid_pos(p.pos))
            && s.leg_start.is_none_or(valid_pos)
            && if n == 0 { s.next == 0 } else { s.next < n };
        ok.then_some(RouteFollower {
            route: s.route,
            arrival_radius_nm: s.arrival_radius_nm,
            next: s.next,
            leg_start: s.leg_start,
            finished: s.finished,
        })
    }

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

    /// The route being followed (a copy taken at activation).
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// Name of the route being followed.
    pub fn route_name(&self) -> &str {
        &self.route.name
    }

    /// Index of the point being sailed to.
    pub fn next_index(&self) -> usize {
        self.next
    }

    /// Sail to point `next`, on the leg from the point before it (from the
    /// boat for the first one). The caller checks that `next` is a point of
    /// the route.
    pub fn go_to(&mut self, next: usize) {
        debug_assert!(next < self.route.points.len());
        self.next = next;
        self.leg_start = next.checked_sub(1).map(|i| self.route.points[i].pos);
        self.finished = false;
    }

    /// `r` has the same points in the same places as the followed route
    /// (to 1e-9°: a copy back from JSON may move a position by its last
    /// digit). Names and notes may differ.
    pub fn same_course(&self, r: &Route) -> bool {
        const TOL_DEG: f64 = 1e-9;
        r.id == self.route.id
            && r.points.len() == self.route.points.len()
            && r.points.iter().zip(&self.route.points).all(|(a, b)| {
                (a.pos.lat - b.pos.lat).abs() <= TOL_DEG && (a.pos.lon - b.pos.lon).abs() <= TOL_DEG
            })
    }

    /// Take a new name for the route. The points and the progress stay.
    pub(crate) fn rename(&mut self, name: &str) {
        self.route.name = name.to_string();
    }

    /// Take `r`'s names and positions, keeping the progress. Only for a
    /// route with the same course (see `same_course`).
    pub fn set_route(&mut self, r: Route) {
        debug_assert!(self.same_course(&r));
        self.route = r;
    }

    /// `eta_sog_kn` is the speed the ETA uses (the smoothed one); the rest
    /// follows the raw fix.
    pub fn update(&mut self, fix: &PositionFix, eta_sog_kn: Option<f64>) -> FollowStatus {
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
        let eta = match eta_sog_kn {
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
            eta: None,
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
    fn saved_round_trip_mid_route() {
        let r = route(&[("A", north(1.0)), ("B", north(2.0)), ("C", north(3.0))]);
        let mut f = RouteFollower::new(r, 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        f.update(&fix(north(1.0), Some(5.0)), Some(5.0));
        let json = serde_json::to_string(&f.saved()).unwrap();
        let back: SavedFollow = serde_json::from_str(&json).unwrap();
        let mut g = RouteFollower::from_saved(back).unwrap();
        let (a, b) = (f.saved(), g.saved());
        // JSON may move a position by the last digit; nothing else changes.
        assert_eq!((a.next, a.finished, a.version), (b.next, b.finished, 1));
        assert_eq!(a.route.points.len(), b.route.points.len());
        assert_eq!(a.route.id, b.route.id);
        // Both go on the same way from the same fix.
        let a = f.update(&fix(north(1.5), Some(5.0)), Some(5.0));
        let b = g.update(&fix(north(1.5), Some(5.0)), Some(5.0));
        assert_eq!((a.next_index, a.finished), (b.next_index, b.finished));
        assert!((a.dtw_nm - b.dtw_nm).abs() < 1e-9);
        assert_eq!(b.next_index, 1);
        // A finished follower stays finished.
        let mut h = RouteFollower::new(route(&[("A", north(1.0))]), 0.05);
        h.update(&fix(O, Some(5.0)), Some(5.0));
        h.update(&fix(north(1.0), Some(5.0)), Some(5.0));
        assert!(h.saved().finished);
        let mut h2 = RouteFollower::from_saved(h.saved()).unwrap();
        assert!(h2.update(&fix(north(0.5), Some(5.0)), Some(5.0)).finished);
    }

    #[test]
    fn from_saved_rejects_bad() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        let good = f.saved();
        assert!(RouteFollower::from_saved(good.clone()).is_some());
        let bad = |edit: &dyn Fn(&mut SavedFollow)| {
            let mut s = good.clone();
            edit(&mut s);
            assert!(RouteFollower::from_saved(s).is_none());
        };
        bad(&|s| s.version = 2);
        bad(&|s| s.version = 0);
        bad(&|s| s.next = 2);
        bad(&|s| s.next = 99);
        bad(&|s| s.arrival_radius_nm = 0.0);
        bad(&|s| s.arrival_radius_nm = -1.0);
        bad(&|s| s.arrival_radius_nm = f64::NAN);
        bad(&|s| s.arrival_radius_nm = f64::INFINITY);
        bad(&|s| s.route.points[0].pos.lat = f64::NAN);
        bad(&|s| s.route.points[1].pos.lon = 200.0);
        bad(&|s| s.route.points[1].pos.lat = -91.0);
        bad(&|s| {
            s.leg_start = Some(LatLon {
                lat: f64::INFINITY,
                lon: 0.0,
            })
        });
        // An empty route is followed as finished, with next 0 only.
        let empty = RouteFollower::new(route(&[]), 0.05).saved();
        assert!(RouteFollower::from_saved(empty.clone()).is_some());
        let mut e = empty;
        e.next = 1;
        assert!(RouteFollower::from_saved(e).is_none());
    }

    #[test]
    fn go_to_starts_the_leg_at_the_point_before() {
        let r = route(&[("A", north(1.0)), ("B", north(2.0)), ("C", north(3.0))]);
        let mut f = RouteFollower::new(r, 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        assert_eq!(f.next_index(), 0);
        f.go_to(2);
        assert_eq!(f.next_index(), 2);
        // 0.1 nm right of the leg B -> C, not of the line from O.
        let s = f.update(
            &fix(destination(north(2.5), 90.0, 0.1), Some(5.0)),
            Some(5.0),
        );
        assert_eq!((s.next_index, s.finished), (2, false));
        assert!((s.xte_nm - 0.1).abs() < 0.001, "{}", s.xte_nm);
        assert_eq!(f.saved().leg_start, Some(north(2.0)));
    }

    #[test]
    fn go_to_first_point_starts_from_the_boat() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        f.update(&fix(north(1.0), Some(5.0)), Some(5.0));
        f.go_to(0);
        assert_eq!((f.next_index(), f.saved().leg_start), (0, None));
        let boat = north(0.5);
        let s = f.update(&fix(boat, Some(5.0)), Some(5.0));
        assert_eq!(s.next_index, 0);
        assert_eq!(f.saved().leg_start, Some(boat));
    }

    #[test]
    fn follower_advances_inside_radius() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        let s = f.update(&fix(O, Some(5.0)), Some(5.0));
        assert_eq!((s.next_index, s.next_name.as_str()), (0, "A"));
        assert!((s.dtw_nm - 1.0).abs() < 0.001);
        let s = f.update(&fix(north(0.97), Some(5.0)), Some(5.0));
        assert_eq!((s.next_index, s.next_name.as_str()), (1, "B"));
        assert!(!s.finished);
    }

    #[test]
    fn follower_does_not_advance_outside_radius() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        assert_eq!(
            f.update(&fix(north(0.9), Some(5.0)), Some(5.0)).next_index,
            0
        );
    }

    #[test]
    fn follower_advances_when_passed_abeam() {
        // Leg O -> A (1 nm north). Boat passes 0.2 nm east of A, outside the radius.
        let a = north(1.0);
        let mut f = RouteFollower::new(route(&[("A", a), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        let abeam = destination(north(0.5), 90.0, 0.2);
        assert_eq!(f.update(&fix(abeam, Some(5.0)), Some(5.0)).next_index, 0);
        let beyond = destination(north(1.1), 90.0, 0.2);
        assert_eq!(f.update(&fix(beyond, Some(5.0)), Some(5.0)).next_index, 1);
    }

    #[test]
    fn follower_finishes_at_last_point() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0)), ("B", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        f.update(&fix(north(1.0), Some(5.0)), Some(5.0));
        let s = f.update(&fix(north(2.0), Some(5.0)), Some(5.0));
        assert!(s.finished);
        assert_eq!(s.next_index, 1);
        assert_eq!(s.eta, None);
        // Stays finished, even if the boat drifts away.
        assert!(f.update(&fix(north(1.5), Some(5.0)), Some(5.0)).finished);
    }

    #[test]
    fn xte_sign_matches_side() {
        let mut f = RouteFollower::new(route(&[("A", north(2.0))]), 0.05);
        f.update(&fix(O, Some(5.0)), Some(5.0));
        // Heading north, east is starboard (right): positive.
        let right = f.update(
            &fix(destination(north(1.0), 90.0, 0.1), Some(5.0)),
            Some(5.0),
        );
        assert!((right.xte_nm - 0.1).abs() < 0.001, "{}", right.xte_nm);
        let left = f.update(
            &fix(destination(north(1.0), 270.0, 0.1), Some(5.0)),
            Some(5.0),
        );
        assert!((left.xte_nm + 0.1).abs() < 0.001, "{}", left.xte_nm);
    }

    #[test]
    fn eta_none_when_stopped() {
        let mut f = RouteFollower::new(route(&[("A", north(3.0))]), 0.05);
        assert_eq!(f.update(&fix(O, Some(0.05)), Some(0.05)).eta, None);
        assert_eq!(f.update(&fix(O, None), None).eta, None);
        let s = f.update(&fix(O, Some(6.0)), Some(6.0));
        assert_eq!(s.eta, Some(t0() + Duration::minutes(30)));
    }

    #[test]
    fn eta_uses_given_speed_not_fix_speed() {
        let mut f = RouteFollower::new(route(&[("A", north(3.0))]), 0.05);
        let s = f.update(&fix(O, Some(2.0)), Some(4.0));
        assert_eq!(s.eta, Some(t0() + Duration::minutes(45)));
    }

    #[test]
    fn empty_route_is_finished_immediately() {
        let mut f = RouteFollower::new(route(&[]), 0.05);
        let s = f.update(&fix(O, Some(5.0)), Some(5.0));
        assert!(s.finished);
        assert_eq!((s.next_index, s.next_name.as_str(), s.eta), (0, "", None));
        assert!(s.dtw_nm == 0.0 && s.btw_deg == 0.0 && s.xte_nm == 0.0);
    }

    #[test]
    fn single_point_route_finishes_on_arrival() {
        let mut f = RouteFollower::new(route(&[("A", north(1.0))]), 0.05);
        assert!(!f.update(&fix(O, Some(5.0)), Some(5.0)).finished);
        assert!(f.update(&fix(north(1.0), Some(5.0)), Some(5.0)).finished);
    }

    #[test]
    fn duplicate_consecutive_waypoints_do_not_stall_or_nan() {
        let mut f = RouteFollower::new(
            route(&[("A", north(1.0)), ("A2", north(1.0)), ("B", north(2.0))]),
            0.05,
        );
        f.update(&fix(O, Some(5.0)), Some(5.0));
        let s = f.update(&fix(north(1.0), Some(5.0)), Some(5.0));
        assert_eq!(s.next_index, 2);
        assert!(s.dtw_nm.is_finite() && s.btw_deg.is_finite() && s.xte_nm.is_finite());
        // Boat starting exactly on a zero-length first leg.
        let mut g = RouteFollower::new(route(&[("A", O), ("B", north(1.0))]), 0.05);
        let s = g.update(&fix(O, Some(5.0)), Some(5.0));
        assert_eq!(s.next_index, 1);
        assert!(s.xte_nm.is_finite());
    }
}
