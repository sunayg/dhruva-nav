// SPDX-License-Identifier: GPL-3.0-or-later

use chrono::{DateTime, Utc};
use dhruva_core::{LatLon, destination};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FixSource {
    Device,
    Simulator,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionFix {
    pub pos: LatLon,
    pub sog_kn: Option<f64>,
    pub cog_deg: Option<f64>,
    pub accuracy_m: Option<f64>,
    pub time: DateTime<Utc>,
    pub source: FixSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimConfig {
    pub start: LatLon,
    pub sog_kn: f64,
    pub cog_deg: f64,
}

/// Dead-reckoning position source: straight great-circle run from `start`.
#[derive(Debug, Clone)]
pub struct Simulator {
    cfg: SimConfig,
    t0: DateTime<Utc>,
}

impl Simulator {
    pub fn new(cfg: SimConfig, t0: DateTime<Utc>) -> Self {
        Self { cfg, t0 }
    }

    /// Fix at time `t`. Times before `t0` give the start position.
    pub fn fix_at(&self, t: DateTime<Utc>) -> PositionFix {
        let hours = ((t - self.t0).num_milliseconds().max(0) as f64) / 3_600_000.0;
        let pos = destination(self.cfg.start, self.cfg.cog_deg, self.cfg.sog_kn * hours);
        PositionFix {
            pos,
            sog_kn: Some(self.cfg.sog_kn),
            cog_deg: Some(self.cfg.cog_deg),
            accuracy_m: Some(5.0),
            time: t,
            source: FixSource::Simulator,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use dhruva_core::distance_nm;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 19, 12, 0, 0).unwrap()
    }

    #[test]
    fn simulator_moves_north_at_6kn() {
        let start = LatLon {
            lat: 10.0,
            lon: 70.0,
        };
        let sim = Simulator::new(
            SimConfig {
                start,
                sog_kn: 6.0,
                cog_deg: 0.0,
            },
            t0(),
        );
        let f = sim.fix_at(t0() + Duration::minutes(10));
        assert!((distance_nm(start, f.pos) - 1.0).abs() < 0.001);
        assert!(f.pos.lat > start.lat);
        assert!((f.pos.lon - start.lon).abs() < 1e-9);
        assert_eq!(f.source, FixSource::Simulator);
        assert_eq!(f.accuracy_m, Some(5.0));
        assert_eq!(f.sog_kn, Some(6.0));
        assert_eq!(f.cog_deg, Some(0.0));
    }

    #[test]
    fn simulator_before_t0_stays_at_start() {
        let start = LatLon {
            lat: 10.0,
            lon: 70.0,
        };
        let sim = Simulator::new(
            SimConfig {
                start,
                sog_kn: 6.0,
                cog_deg: 90.0,
            },
            t0(),
        );
        assert_eq!(sim.fix_at(t0() - Duration::minutes(5)).pos, start);
    }
}
