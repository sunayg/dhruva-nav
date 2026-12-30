// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The `fields` service on the wire (WIT `fields`, spec §7.5): gridded data
//! such as wind and waves.
//!
//! A field is passed in one call by the plugin, but it can be about 16 MB,
//! so on the wire it travels in numbered parts (the way layers do) and a
//! read comes back in parts. A part carries raw little-endian `f32` bytes
//! (a byte string decodes in one step and is not charged per element), and
//! is at most [`MAX_FIELD_PART_BYTES`], so the engine's reader (4 MiB per
//! message, counted as body twice plus charged collections) accepts it.
//!
//! The values of all grids of a field travel as one stream: grid 0, then
//! grid 1, and so on. Inside a grid a vector quantity has all its u values,
//! then all its v values (as the WIT says). All grids of one field have the
//! same area, columns and rows, so the head says them once.

use crate::bounds::*;
use crate::data_check::{MAX_PANEL_TIME_MS, MIN_PANEL_TIME_MS};
use crate::msg::HostError;
use serde::{Deserialize, Serialize};

/// Most bytes of grid values in one part, on the wire either way. One part
/// decodes well under the engine's 4 MiB per message.
pub const MAX_FIELD_PART_BYTES: usize = 1 << 20;
/// Most time steps in a field (hourly for ten days).
pub const MAX_FIELD_STEPS: usize = 241;
/// Most fields a plugin may have.
pub const MAX_FIELDS_PER_PLUGIN: usize = 64;
/// Most points in one grid.
pub const MAX_FIELD_POINTS: u64 = 4_000_000;
/// Most points in one `sample`.
pub const MAX_SAMPLE_POINTS: usize = 10_000;
/// Most fields in one `sample`.
pub const MAX_SAMPLE_FIELDS: usize = 16;
/// Most bytes of one field's answer to `sample` (two values a point).
pub const MAX_SAMPLE_BYTES: usize = MAX_SAMPLE_POINTS * 2 * 4;
/// Most fields a `list-fields` answer carries.
pub const MAX_LISTED_FIELDS: usize = 2048;
/// Most bytes of grid data one plugin may hold, as far as the host can say
/// (the WIT: 128 MiB, 64 MiB on Android). The engine's field store holds
/// the plugin to its own, possibly smaller, share.
#[cfg(not(target_os = "android"))]
pub const MAX_FIELD_PLUGIN_BYTES: u64 = 128 << 20;
#[cfg(target_os = "android")]
pub const MAX_FIELD_PLUGIN_BYTES: u64 = 64 << 20;
/// Longest dataset id, in bytes.
pub const MAX_DATASET_BYTES: usize = 64;
/// Longest `source` text, in chars.
pub const MAX_SOURCE_CHARS: usize = 200;

/// A box, as the WIT `bbox`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bbox {
    pub south_deg: f64,
    pub west_deg: f64,
    pub north_deg: f64,
    pub east_deg: f64,
}

/// What a field holds (WIT `field-quantity`; a closed list).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FieldQuantity {
    WindMps,
    GustMps,
    PressureMslPa,
    CurrentMps,
    WaveHeightM,
    WaveDirMeanFromDeg,
    WaveDirPeakFromDeg,
    WavePeriodMeanS,
    WavePeriodPeakS,
    WindWaveHeightM,
    WindWaveDirFromDeg,
    WindWavePeriodS,
    SwellHeightM,
    SwellDirFromDeg,
    SwellPeriodS,
    RainRateKgM2S,
    AirTemperatureK,
    SeaTemperatureK,
    CapeJKg,
    CloudCoverPct,
}

impl FieldQuantity {
    /// Wind and current: a grid holds all u, then all v.
    pub fn is_vector(self) -> bool {
        matches!(self, FieldQuantity::WindMps | FieldQuantity::CurrentMps)
    }

    /// A direction in degrees true: interpolated as an angle.
    pub fn is_angle(self) -> bool {
        matches!(
            self,
            FieldQuantity::WaveDirMeanFromDeg
                | FieldQuantity::WaveDirPeakFromDeg
                | FieldQuantity::WindWaveDirFromDeg
                | FieldQuantity::SwellDirFromDeg
        )
    }

    /// Values per point.
    pub fn components(self) -> usize {
        if self.is_vector() { 2 } else { 1 }
    }
}

/// Where in the air a value is (WIT `field-level`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum FieldLevel {
    Surface,
    HeightM(f64),
    LevelHpa(f64),
    Sequence(u8),
}

/// What a plugin gives when it publishes (WIT `field-meta`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldMeta {
    #[serde(deserialize_with = "bytes_str::<_, 256>")]
    pub dataset: String,
    pub quantity: FieldQuantity,
    pub level: FieldLevel,
    pub part: u8,
    pub run_time_ms: i64,
    /// More than [`MAX_FIELD_STEPS`] is refused by the rules, not by the
    /// decoder, so a plugin's mistake is `too-large` and not a dead host.
    #[serde(deserialize_with = "capped_vec::<_, _, 1024>")]
    pub valid_times_ms: Vec<i64>,
    #[serde(deserialize_with = "bytes_str::<_, 1024>")]
    pub source: String,
}

impl FieldMeta {
    /// Does `other` name the same field? Identity inside one plugin is
    /// (`dataset`, `quantity`, `level`, `part`).
    pub fn same_identity(&self, other: &FieldMeta) -> bool {
        self.dataset == other.dataset
            && self.quantity == other.quantity
            && self.level == other.level
            && self.part == other.part
    }
}

/// What `list-fields` returns for a field (WIT `field-info`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldInfo {
    #[serde(deserialize_with = "bytes_str::<_, 256>")]
    pub id: String,
    /// Stamped by the engine.
    #[serde(deserialize_with = "bytes_str::<_, 256>")]
    pub publisher: String,
    pub meta: FieldMeta,
    pub area: Bbox,
    pub columns: u32,
    pub rows: u32,
    /// On the chart now: its plugin shows it and is switched on.
    pub shown: bool,
}

/// How `fields.show` asks for a field to be drawn (WIT `field-look`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LookName {
    Barbs,
    Arrows,
    Isolines,
    IsolinesFine,
    Shading,
    Numbers,
}

/// One field to draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldShow {
    #[serde(deserialize_with = "bytes_str::<_, 256>")]
    pub field: String,
    pub look: LookName,
}

/// One grid in the plugin's own memory (WIT `grid`): not a message, the
/// values travel as bytes in parts.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub area: Bbox,
    pub columns: u32,
    pub rows: u32,
    /// Row-major; twice `columns * rows` for a vector quantity.
    pub values: Vec<f32>,
}

/// What `read-grid` returns (WIT `grid-set`).
#[derive(Debug, Clone, PartialEq)]
pub struct GridSet {
    pub run_time_ms: i64,
    pub valid_times_ms: Vec<i64>,
    pub grids: Vec<Grid>,
}

/// The first part of a published field: what it is and the shape of every
/// grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldHead {
    /// `Some(id)`: a `replace` of that field; `None`: a `publish`.
    #[serde(deserialize_with = "opt_bytes_str::<_, 256>")]
    pub replaces: Option<String>,
    pub meta: FieldMeta,
    pub area: Bbox,
    pub columns: u32,
    pub rows: u32,
}

impl FieldHead {
    /// How many `f32` values the whole field has, or `None` if that does
    /// not fit a `u64`.
    pub fn total_values(&self) -> Option<u64> {
        u64::from(self.columns)
            .checked_mul(u64::from(self.rows))?
            .checked_mul(self.meta.quantity.components() as u64)?
            .checked_mul(self.meta.valid_times_ms.len() as u64)
    }
}

/// One part of a field sent in parts (see [`crate::Request::FieldPart`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldPart {
    /// The host's number for this upload (a plugin may have two at once).
    pub upload: u32,
    /// 0 for the first part, then 1, 2, … with no gap.
    pub seq: u32,
    /// In part 0 only.
    pub head: Option<FieldHead>,
    /// `f32` little-endian, at most [`MAX_FIELD_PART_BYTES`], a multiple
    /// of 4.
    #[serde(
        serialize_with = "ser_bytes",
        deserialize_with = "capped_bytes::<_, MAX_FIELD_PART_BYTES>"
    )]
    pub values_le: Vec<u8>,
}

/// The shape of what a read returns, in part 0 of the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridHead {
    pub run_time_ms: i64,
    #[serde(deserialize_with = "capped_vec::<_, _, 1024>")]
    pub valid_times_ms: Vec<i64>,
    pub area: Bbox,
    pub columns: u32,
    pub rows: u32,
}

/// One part of the answer to a read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridPart {
    /// How many parts the answer has (the same in each).
    pub parts: u32,
    /// Which version of the field this is: a `replace` between two parts
    /// changes it, and the host then starts again.
    pub generation: u64,
    /// In part 0 only.
    pub head: Option<GridHead>,
    #[serde(
        serialize_with = "ser_bytes",
        deserialize_with = "capped_bytes::<_, MAX_FIELD_PART_BYTES>"
    )]
    pub values_le: Vec<u8>,
}

// ---------------------------------------------------------------- helpers

/// `f32` values as little-endian bytes.
pub fn floats_to_le(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// Little-endian bytes as `f32` values. `None` if the length is not a
/// multiple of 4.
pub fn le_to_floats(b: &[u8]) -> Option<Vec<f32>> {
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let (chunks, _) = b.as_chunks::<4>();
    Some(chunks.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

// ---------------------------------------------------------------- rules

fn invalid(t: impl Into<String>) -> HostError {
    HostError::InvalidInput(t.into())
}

/// A dataset id: 1 to 64 bytes of ASCII letters, digits, `.`, `-`, `_`.
pub fn check_dataset(d: &str) -> Result<(), HostError> {
    if d.is_empty()
        || d.len() > MAX_DATASET_BYTES
        || !d
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    {
        return Err(invalid(
            "dataset: 1 to 64 ASCII letters, digits, '.', '-' or '_'",
        ));
    }
    Ok(())
}

/// A box on the globe: every number finite, latitudes in -90 to 90,
/// longitudes in -180 to 180, south not above north, west below east.
pub fn check_bbox(a: &Bbox, what: &str) -> Result<(), HostError> {
    if ![a.south_deg, a.west_deg, a.north_deg, a.east_deg]
        .iter()
        .all(|x| x.is_finite())
    {
        return Err(invalid(format!("{what} is not a number")));
    }
    if !(-90.0..=90.0).contains(&a.south_deg)
        || !(-90.0..=90.0).contains(&a.north_deg)
        || !(-180.0..=180.0).contains(&a.west_deg)
        || !(-180.0..=180.0).contains(&a.east_deg)
    {
        return Err(invalid(format!(
            "{what} is outside the globe (latitudes -90 to 90, longitudes -180 to 180)"
        )));
    }
    if a.south_deg > a.north_deg || a.west_deg >= a.east_deg {
        return Err(invalid(format!(
            "{what}: south is above north, or west is not below east"
        )));
    }
    Ok(())
}

/// A point on the globe, for `sample`.
pub fn check_field_point(lat: f64, lon: f64) -> Result<(), HostError> {
    if !lat.is_finite()
        || !lon.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lon)
    {
        return Err(invalid("a point is not on Earth"));
    }
    Ok(())
}

/// The rules for a field, from the head: the same in the host (which
/// refuses with the error and sends nothing) and the engine. `max_bytes` is
/// the most grid data one plugin may hold. A field over a count limit is
/// `too-large`; bad numbers or a bad shape are `invalid-input`. Nothing is
/// stored when either is returned.
pub fn check_field_head(h: &FieldHead, max_bytes: u64) -> Result<(), HostError> {
    let m = &h.meta;
    check_dataset(&m.dataset)?;
    if m.part > 1 {
        return Err(invalid("part is 0 or 1"));
    }
    match m.level {
        FieldLevel::HeightM(x) | FieldLevel::LevelHpa(x) if !x.is_finite() || x < 0.0 => {
            return Err(invalid(
                "level: a height or pressure must be a number, 0 or more",
            ));
        }
        FieldLevel::Sequence(0) => return Err(invalid("level: sequence starts at 1")),
        _ => {}
    }
    if m.source.chars().take(MAX_SOURCE_CHARS + 1).count() > MAX_SOURCE_CHARS {
        return Err(invalid(format!(
            "source is longer than {MAX_SOURCE_CHARS} chars"
        )));
    }
    let t = &m.valid_times_ms;
    if t.len() > MAX_FIELD_STEPS {
        return Err(HostError::TooLarge);
    }
    if t.is_empty() {
        return Err(invalid("a field needs at least one valid time"));
    }
    if t.windows(2).any(|w| w[1] <= w[0]) {
        return Err(invalid("valid times must be strictly ascending"));
    }
    // The range every plugin time keeps (as the timed layers'), so the
    // engine's sums on times never overflow.
    let in_range = |ms: i64| (MIN_PANEL_TIME_MS..=MAX_PANEL_TIME_MS).contains(&ms);
    if !in_range(m.run_time_ms) || !t.iter().all(|&ms| in_range(ms)) {
        return Err(invalid("run and valid times must be in 1970 to 9999"));
    }
    check_bbox(&h.area, "the grid area")?;
    if h.area.south_deg >= h.area.north_deg {
        return Err(invalid("the grid area: south is not below north"));
    }
    if m.part == 1 && h.area.west_deg != -180.0 {
        return Err(invalid("part 1 starts at west-deg -180"));
    }
    if h.columns < 2 || h.rows < 2 {
        return Err(invalid("a grid needs at least 2 columns and 2 rows"));
    }
    if u64::from(h.columns) * u64::from(h.rows) > MAX_FIELD_POINTS {
        return Err(HostError::TooLarge);
    }
    let bytes = h
        .total_values()
        .and_then(|n| n.checked_mul(4))
        .ok_or(HostError::TooLarge)?;
    if bytes > max_bytes {
        return Err(HostError::TooLarge);
    }
    Ok(())
}
