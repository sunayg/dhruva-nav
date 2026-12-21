// SPDX-License-Identifier: GPL-3.0-or-later
//! Constituent speeds, equilibrium arguments and node factors read from a TCD file.

use std::ops::RangeInclusive;

use crate::error::TideError;

#[derive(Debug, Clone, PartialEq)]
pub struct Constituent {
    pub name: String,
    pub speed_deg_per_hr: f64,
}

#[derive(Debug, Clone)]
pub struct Tables {
    pub first_year: i32,
    pub constituents: Vec<Constituent>,
    pub(crate) equilibrium_deg: Vec<Vec<f32>>,
    pub(crate) node_factor: Vec<Vec<f32>>,
}

impl Tables {
    pub fn years(&self) -> RangeInclusive<i32> {
        let n = self.equilibrium_deg.first().map_or(0, Vec::len);
        let n = i32::try_from(n).unwrap_or(i32::MAX);
        let last = self.first_year.saturating_add(n).saturating_sub(1);
        self.first_year..=last
    }

    fn lookup(&self, table: &[Vec<f32>], c: usize, year: i32) -> Result<f64, TideError> {
        let row = table
            .get(c)
            .ok_or_else(|| TideError::InvalidInput(format!("no constituent number {c}")))?;
        let idx = i64::from(year) - i64::from(self.first_year);
        usize::try_from(idx)
            .ok()
            .and_then(|i| row.get(i))
            .map(|v| f64::from(*v))
            .ok_or(TideError::YearOutOfRange { year })
    }

    /// Equilibrium argument in degrees, for constituent `c` at the start of `year`.
    pub fn equilibrium_deg(&self, c: usize, year: i32) -> Result<f64, TideError> {
        self.lookup(&self.equilibrium_deg, c, year)
    }

    /// Node factor for constituent `c` in `year`.
    pub fn node_factor(&self, c: usize, year: i32) -> Result<f64, TideError> {
        self.lookup(&self.node_factor, c, year)
    }
}
