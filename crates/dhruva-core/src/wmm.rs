// SPDX-License-Identifier: GPL-3.0-or-later
//! World Magnetic Model (WMM) 2025: magnetic variation anywhere on Earth.
//!
//! A port of the steps in NOAA's `MAG_Geomag` (public domain), in `f64`.
//! The coefficients come from NOAA's `WMM.COF` (see `data/README.md`).
//! The model is used past its expiry date: it is never refused, and the
//! caller decides how to warn.

use std::sync::OnceLock;

use chrono::{DateTime, Datelike, NaiveDate, Utc};

/// Highest degree and order of the model.
const N_MAX: usize = 12;
/// Number of (n, m) pairs for n in 0..=12, m in 0..=n.
const N_TERMS: usize = (N_MAX + 1) * (N_MAX + 2) / 2;
/// Model validity in years from its epoch.
const VALID_YEARS: f64 = 5.0;
/// WGS84 semi-major axis, km.
const WGS84_A_KM: f64 = 6378.137;
/// WGS84 flattening.
const WGS84_F: f64 = 1.0 / 298.257223563;
/// WMM reference radius, km.
const REF_RADIUS_KM: f64 = 6371.2;
/// Below this horizontal intensity (nT) the compass is not usable.
const BLACKOUT_H_NT: f64 = 2000.0;
/// Below this horizontal intensity (nT) the value is flagged as unreliable.
const CAUTION_H_NT: f64 = 6000.0;
/// Within this many degrees of a geographic pole, use the pole formula.
const POLE_LIMIT_DEG: f64 = 0.001;

/// How far to trust the variation at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MagZone {
    /// Normal.
    Normal,
    /// Weak horizontal field (2000 to 6000 nT): less reliable.
    Caution,
    /// Horizontal field under 2000 nT: a compass is not usable here.
    Blackout,
}

/// The field at one place and time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MagField {
    /// Magnetic variation (declination), degrees, east positive.
    pub var_deg: f64,
    /// Change of the variation per year, degrees per year.
    pub annual_change_deg: f64,
    /// Horizontal field intensity, nT.
    pub h_nt: f64,
    /// Reliability zone.
    pub zone: MagZone,
    /// One-sigma error of the variation, degrees (NOAA error model).
    pub uncertainty_deg: f64,
}

/// A coefficient file that cannot be used.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum WmmError {
    /// No text at all.
    #[error("the file is empty")]
    Empty,
    /// The first line is wrong.
    #[error("line 1: {0}")]
    Header(String),
    /// A coefficient row is wrong.
    #[error("line {line}: {msg}")]
    Row {
        /// 1-based line number.
        line: usize,
        /// What is wrong.
        msg: String,
    },
    /// Rows are missing.
    #[error("degree {have}, need {need}")]
    Incomplete {
        /// Highest degree that has every row.
        have: usize,
        /// Degree the model needs.
        need: usize,
    },
}

/// A parsed World Magnetic Model.
#[derive(Debug, Clone)]
pub struct WmmModel {
    epoch: f64,
    name: String,
    coef_date: String,
    g: [f64; N_TERMS],
    h: [f64; N_TERMS],
    gdot: [f64; N_TERMS],
    hdot: [f64; N_TERMS],
}

fn idx(n: usize, m: usize) -> usize {
    n * (n + 1) / 2 + m
}

impl WmmModel {
    /// Parse the text of a `WMM.COF` file.
    pub fn parse(text: &str) -> Result<WmmModel, WmmError> {
        let mut lines = text.lines().enumerate();
        let (_, head) = lines
            .find(|(_, l)| !l.trim().is_empty())
            .ok_or(WmmError::Empty)?;
        let f: Vec<&str> = head.split_whitespace().collect();
        if f.len() < 3 {
            return Err(WmmError::Header(
                "need epoch, model name and date".to_string(),
            ));
        }
        let epoch: f64 = f[0]
            .parse()
            .ok()
            .filter(|e: &f64| e.is_finite())
            .ok_or_else(|| WmmError::Header("epoch is not a number".to_string()))?;
        let mut model = WmmModel {
            epoch,
            name: f[1].to_string(),
            coef_date: f[2].to_string(),
            g: [0.0; N_TERMS],
            h: [0.0; N_TERMS],
            gdot: [0.0; N_TERMS],
            hdot: [0.0; N_TERMS],
        };
        let mut seen = [false; N_TERMS];
        for (i, line) in lines {
            let line_no = i + 1;
            let t = line.trim();
            if t.starts_with("9999") {
                break;
            }
            if t.is_empty() {
                continue;
            }
            let row_err = |msg: &str| WmmError::Row {
                line: line_no,
                msg: msg.to_string(),
            };
            let f: Vec<&str> = t.split_whitespace().collect();
            if f.len() != 6 {
                return Err(row_err("need 6 fields"));
            }
            let n: usize = f[0].parse().map_err(|_| row_err("not a whole number"))?;
            let m: usize = f[1].parse().map_err(|_| row_err("not a whole number"))?;
            if n == 0 || n > N_MAX || m > n {
                return Err(row_err("degree or order out of range"));
            }
            let mut v = [0.0f64; 4];
            for (k, slot) in v.iter_mut().enumerate() {
                *slot = f[k + 2]
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| row_err("not a number"))?;
            }
            let i = idx(n, m);
            if seen[i] {
                return Err(row_err("row appears twice"));
            }
            seen[i] = true;
            model.g[i] = v[0];
            model.h[i] = v[1];
            model.gdot[i] = v[2];
            model.hdot[i] = v[3];
        }
        for n in 1..=N_MAX {
            if !(0..=n).all(|m| seen[idx(n, m)]) {
                return Err(WmmError::Incomplete {
                    have: n - 1,
                    need: N_MAX,
                });
            }
        }
        Ok(model)
    }

    /// The model shipped with Dhruva (WMM-2025), parsed once.
    pub fn bundled() -> &'static WmmModel {
        static MODEL: OnceLock<WmmModel> = OnceLock::new();
        MODEL.get_or_init(|| {
            WmmModel::parse(include_str!("../data/WMM.COF"))
                .expect("the bundled WMM.COF is valid (checked by tests)")
        })
    }

    /// Epoch of the coefficients, as a decimal year.
    pub fn epoch(&self) -> f64 {
        self.epoch
    }

    /// Model name, for example "WMM-2025".
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Release date of the coefficients, as written in the file header.
    pub fn coef_date(&self) -> &str {
        &self.coef_date
    }

    /// End of the model's five years, as a decimal year.
    pub fn valid_to_year(&self) -> f64 {
        self.epoch + VALID_YEARS
    }

    /// The magnetic field at a place (WGS84 latitude and longitude in
    /// degrees, height above the ellipsoid in km) at a decimal year.
    /// Years outside the model's five are still computed.
    pub fn field(&self, lat_deg: f64, lon_deg: f64, height_km: f64, year: f64) -> MagField {
        let dt = year - self.epoch;
        let lat_deg = lat_deg.clamp(-90.0, 90.0);

        // Geodetic to geocentric spherical.
        let phi = lat_deg.to_radians();
        let (sin_phi, cos_phi) = phi.sin_cos();
        let e2 = WGS84_F * (2.0 - WGS84_F);
        let rc = WGS84_A_KM / (1.0 - e2 * sin_phi * sin_phi).sqrt();
        let xp = (rc + height_km) * cos_phi;
        let zp = (rc * (1.0 - e2) + height_km) * sin_phi;
        let r = xp.hypot(zp);
        let lat_sph = (zp / r).asin();
        let lon = lon_deg.to_radians();

        let (main, sv) = self.sum(lat_sph, lon, r, dt);

        // Rotate from geocentric to geodetic axes.
        let psi = lat_sph - phi;
        let (sin_psi, cos_psi) = psi.sin_cos();
        let rotate = |(bx, by, bz): (f64, f64, f64)| {
            (bx * cos_psi - bz * sin_psi, by, bz * cos_psi + bx * sin_psi)
        };
        let (x, y, _z) = rotate(main);
        let (xdot, ydot, _zdot) = rotate(sv);

        let h_nt = x.hypot(y);
        let var_deg = y.atan2(x).to_degrees();
        let annual_change_deg = if h_nt > 0.0 {
            ((x * ydot - y * xdot) / (x * x + y * y)).to_degrees()
        } else {
            0.0
        };
        // A NaN H (bad input) is not usable either: fail safe to blackout.
        let zone = if !h_nt.is_finite() || h_nt < BLACKOUT_H_NT {
            MagZone::Blackout
        } else if h_nt < CAUTION_H_NT {
            MagZone::Caution
        } else {
            MagZone::Normal
        };
        let uncertainty_deg = (0.26f64.powi(2) + (5417.0 / h_nt).powi(2)).sqrt();
        MagField {
            var_deg,
            annual_change_deg,
            h_nt,
            zone,
            uncertainty_deg,
        }
    }

    /// Sum the spherical harmonics. Returns the field (north, east, down)
    /// and its secular variation (per year), in geocentric axes.
    fn sum(
        &self,
        lat_sph: f64,
        lon: f64,
        r_km: f64,
        dt: f64,
    ) -> ((f64, f64, f64), (f64, f64, f64)) {
        let x = lat_sph.sin();
        let z = lat_sph.cos();
        let (p, dp) = legendre(x, z);
        let ratio = REF_RADIUS_KM / r_km;
        let at_pole = (90.0 - lat_sph.to_degrees().abs()) <= POLE_LIMIT_DEG;
        let pole = at_pole.then(|| pole_legendre(x));

        let mut field = (0.0, 0.0, 0.0);
        let mut sv = (0.0, 0.0, 0.0);
        let mut rr = ratio * ratio; // (re/r)^(n+2), starting at n = 0
        for n in 1..=N_MAX {
            rr *= ratio;
            for m in 0..=n {
                let i = idx(n, m);
                let (sin_ml, cos_ml) = (m as f64 * lon).sin_cos();
                let g = self.g[i] + dt * self.gdot[i];
                let h = self.h[i] + dt * self.hdot[i];
                let a = g * cos_ml + h * sin_ml;
                let b = g * sin_ml - h * cos_ml;
                let ad = self.gdot[i] * cos_ml + self.hdot[i] * sin_ml;
                let bd = self.gdot[i] * sin_ml - self.hdot[i] * cos_ml;
                let np1 = (n + 1) as f64;
                let mf = m as f64;
                field.2 -= rr * a * np1 * p[i];
                field.1 += rr * b * mf * p[i];
                field.0 += rr * a * dp[i];
                sv.2 -= rr * ad * np1 * p[i];
                sv.1 += rr * bd * mf * p[i];
                sv.0 += rr * ad * dp[i];
            }
            if let Some(ps) = &pole {
                // Replace the east part: it is 0/0 at the pole.
                let i = idx(n, 1);
                if n == 1 {
                    field.1 = 0.0;
                    sv.1 = 0.0;
                }
                let (sin_l, cos_l) = lon.sin_cos();
                let g = self.g[i] + dt * self.gdot[i];
                let h = self.h[i] + dt * self.hdot[i];
                field.1 += rr * (g * sin_l - h * cos_l) * ps[n];
                sv.1 += rr * (self.gdot[i] * sin_l - self.hdot[i] * cos_l) * ps[n];
            }
        }
        if !at_pole {
            field.1 /= z;
            sv.1 /= z;
        }
        (field, sv)
    }
}

/// Schmidt semi-normalised associated Legendre functions of `x = sin(lat)`
/// (with `z = cos(lat)`), and their derivatives with respect to colatitude.
/// Indexed by `n(n+1)/2 + m`.
fn legendre(x: f64, z: f64) -> ([f64; N_TERMS], [f64; N_TERMS]) {
    let mut p = [0.0; N_TERMS];
    let mut dp = [0.0; N_TERMS];
    p[0] = 1.0;
    for n in 1..=N_MAX {
        for m in 0..=n {
            let i = idx(n, m);
            if n == m {
                let j = idx(n - 1, m - 1);
                p[i] = z * p[j];
                dp[i] = z * dp[j] + x * p[j];
            } else if n == 1 && m == 0 {
                let j = idx(0, 0);
                p[i] = x * p[j];
                dp[i] = x * dp[j] - z * p[j];
            } else {
                let j2 = idx(n - 1, m);
                if m + 2 > n {
                    p[i] = x * p[j2];
                    dp[i] = x * dp[j2] - z * p[j2];
                } else {
                    let j1 = idx(n - 2, m);
                    let k =
                        (((n - 1) * (n - 1) - m * m) as f64) / (((2 * n - 1) * (2 * n - 3)) as f64);
                    p[i] = x * p[j2] - k * p[j1];
                    dp[i] = x * dp[j2] - z * p[j2] - k * dp[j1];
                }
            }
        }
    }
    // Schmidt semi-normalisation.
    let mut norm1 = 1.0;
    for n in 1..=N_MAX {
        let nf = n as f64;
        let mut norm = norm1 * (2.0 * nf - 1.0) / nf;
        norm1 = norm;
        p[idx(n, 0)] *= norm;
        dp[idx(n, 0)] *= norm;
        for m in 1..=n {
            let mf = m as f64;
            let two = if m == 1 { 2.0 } else { 1.0 };
            norm *= ((nf - mf + 1.0) * two / (nf + mf)).sqrt();
            p[idx(n, m)] *= norm;
            dp[idx(n, m)] *= norm;
        }
    }
    (p, dp)
}

/// `P(n, 1) / cos(lat)` at a geographic pole (NOAA's `MAG_SummationSpecial`),
/// Schmidt semi-normalised, for n = 0..=12. `x` is `sin(lat)`, +1 or -1.
fn pole_legendre(x: f64) -> [f64; N_MAX + 1] {
    let mut raw = [0.0; N_MAX + 1];
    let mut ps = [0.0; N_MAX + 1];
    raw[0] = 1.0;
    let mut norm1 = 1.0;
    for n in 1..=N_MAX {
        let nf = n as f64;
        let norm2 = norm1 * (2.0 * nf - 1.0) / nf;
        let norm3 = norm2 * (2.0 * nf / (nf + 1.0)).sqrt();
        norm1 = norm2;
        raw[n] = if n == 1 {
            raw[0]
        } else {
            let k = (((n - 1) * (n - 1) - 1) as f64) / (((2 * n - 1) * (2 * n - 3)) as f64);
            x * raw[n - 1] - k * raw[n - 2]
        };
        ps[n] = raw[n] * norm3;
    }
    ps
}

/// A UTC time as a decimal year, for example mid-year 2025 is about 2025.5.
pub fn decimal_year(t: DateTime<Utc>) -> f64 {
    let year = t.year();
    let start = |y: i32| {
        NaiveDate::from_ymd_opt(y, 1, 1)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|d| d.and_utc().timestamp() as f64)
    };
    match (start(year), start(year + 1)) {
        (Some(a), Some(b)) => year as f64 + (t.timestamp() as f64 - a) / (b - a),
        _ => year as f64,
    }
}
