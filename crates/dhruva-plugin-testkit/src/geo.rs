// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Great circles on the sphere. 1 nm = 1852 m, Earth radius 3440.065 nm.

/// Metres in a nautical mile.
pub const M_PER_NM: f64 = 1852.0;
/// Earth radius, nautical miles.
pub const EARTH_RADIUS_NM: f64 = 3440.065;
/// Earth radius, metres.
pub const EARTH_RADIUS_M: f64 = EARTH_RADIUS_NM * M_PER_NM;

type V3 = [f64; 3];

fn to_vec(lat_deg: f64, lon_deg: f64) -> V3 {
    let (la, lo) = (lat_deg.to_radians(), lon_deg.to_radians());
    [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()]
}

fn from_vec(v: V3) -> (f64, f64) {
    let lat = v[2].atan2(v[0].hypot(v[1])).to_degrees();
    let lon = v[1].atan2(v[0]).to_degrees();
    (lat, lon)
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// The shorter great-circle arc between two points.
#[derive(Debug, Clone, Copy)]
pub struct Arc {
    a: V3,
    b: V3,
    theta: f64,
}

/// The two ends are exactly opposite: there is no one shorter arc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Antipodal;

impl Arc {
    pub fn new(from: (f64, f64), to: (f64, f64)) -> Result<Arc, Antipodal> {
        let a = to_vec(from.0, from.1);
        let b = to_vec(to.0, to.1);
        let sum = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        if norm(sum) < 1e-12 {
            return Err(Antipodal);
        }
        let theta = norm(cross(a, b)).atan2(dot(a, b));
        Ok(Arc { a, b, theta })
    }

    /// Length in metres.
    pub fn len_m(&self) -> f64 {
        self.theta * EARTH_RADIUS_M
    }

    /// The point `d_m` metres from the start, as `(lat, lon)` with the
    /// longitude in -180 to 180.
    pub fn at(&self, d_m: f64) -> (f64, f64) {
        if self.theta < 1e-14 {
            return from_vec(self.a);
        }
        let f = (d_m / self.len_m()).clamp(0.0, 1.0);
        let s = self.theta.sin();
        let wa = ((1.0 - f) * self.theta).sin() / s;
        let wb = (f * self.theta).sin() / s;
        let v = [
            wa * self.a[0] + wb * self.b[0],
            wa * self.a[1] + wb * self.b[1],
            wa * self.a[2] + wb * self.b[2],
        ];
        from_vec(v)
    }
}

/// Great-circle distance in nautical miles.
pub fn distance_nm(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (va, vb) = (to_vec(a.0, a.1), to_vec(b.0, b.1));
    norm(cross(va, vb)).atan2(dot(va, vb)) * EARTH_RADIUS_NM
}

/// A longitude brought into -180 to 180.
pub fn wrap_lon(lon: f64) -> f64 {
    let mut l = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if l == -180.0 && lon > 0.0 {
        l = 180.0;
    }
    l
}
