// SPDX-License-Identifier: Apache-2.0 OR MIT
//! A fake `fields` service: gridded data such as wind,
//! kept in memory. It follows the rules of `host.wit`: validation,
//! limits, bilinear and time-linear `sample`, `read-grid` with its one
//! point of margin, antimeridian parts sampled as one field.

use dhruva_plugin_host::testkit::fields::{
    Bbox, FieldInfo, FieldLevel, FieldMeta, FieldQuantity, Grid, GridSet,
};
use dhruva_plugin_host::testkit::{HostError, LatLon};
use dhruva_plugin_protocol::{FieldShow, HostError as WireError, LookName, MAX_SHOWN_FIELDS};
use std::sync::Mutex;

const MAX_FIELDS_PER_PLUGIN: usize = 64;
const MAX_POINTS_PER_GRID: u64 = 4_000_000;
const MAX_TIME_STEPS: usize = 241;
const MAX_SAMPLE_POINTS: usize = 10_000;
const MAX_SAMPLE_FIELDS: usize = 16;

struct Stored {
    id: String,
    publisher: String,
    meta: FieldMeta,
    grids: Vec<Grid>,
}

/// What the plugin published, as the kit saw it: one entry for each field
/// the plugin published, in the order of first publishing. A test reads it
/// with `Kit::published_fields`.
///
/// The entry shows the field as it is now: after a `replace` the new meta
/// and grids, with `replaced` set; after a `remove` (or `remove-dataset`)
/// the last meta and grids, with `removed` set. Fields added with
/// `add_foreign` are not the plugin's and are not listed.
#[derive(Debug, Clone)]
pub struct PublishedField {
    /// The id the host gave the field.
    pub id: String,
    /// The identity: dataset, quantity, level and part.
    pub dataset: String,
    pub quantity: FieldQuantity,
    pub level: FieldLevel,
    pub part: u8,
    /// The rest of the meta.
    pub source: String,
    pub run_time_ms: i64,
    pub valid_times_ms: Vec<i64>,
    /// The area of the grids (the same for all of them).
    pub area: Bbox,
    /// `(columns, rows)` of each grid, one for each valid time.
    pub grid_shapes: Vec<(u32, u32)>,
    /// All the values of all the grids (a wind or current point has two).
    pub value_count: usize,
    /// Replaced at least once by new data.
    pub replaced: bool,
    /// Removed by the plugin.
    pub removed: bool,
}

impl PublishedField {
    fn new(id: &str, meta: &FieldMeta, grids: &[Grid]) -> PublishedField {
        PublishedField {
            id: id.to_string(),
            dataset: meta.dataset.clone(),
            quantity: meta.quantity,
            level: meta.level,
            part: meta.part,
            source: meta.source.clone(),
            run_time_ms: meta.run_time_ms,
            valid_times_ms: meta.valid_times_ms.clone(),
            area: grids[0].area,
            grid_shapes: grids.iter().map(|g| (g.columns, g.rows)).collect(),
            value_count: grids.iter().map(|g| g.values.len()).sum(),
            replaced: false,
            removed: false,
        }
    }
}

#[derive(Default)]
struct Inner {
    fields: Vec<Stored>,
    next: u64,
    /// What the plugin published, kept after a removal too.
    log: Vec<PublishedField>,
    /// The last `fields.show` list.
    shown: Vec<(String, LookName)>,
}

/// The fields of one fake run. `me` is the plugin's id.
pub struct FakeFields {
    me: String,
    can_read_others: bool,
    inner: Mutex<Inner>,
}

fn invalid(t: impl Into<String>) -> HostError {
    HostError::InvalidInput(t.into())
}

/// The looks the app can draw a quantity with. Numbers fit every one.
fn look_fits(q: FieldQuantity, look: LookName) -> bool {
    use FieldQuantity as Q;
    use LookName as L;
    look == L::Numbers
        || match q {
            Q::WindMps => matches!(look, L::Barbs | L::Shading | L::Arrows),
            Q::GustMps | Q::RainRateKgM2S => look == L::Shading,
            Q::PressureMslPa => matches!(look, L::Isolines | L::IsolinesFine | L::Shading),
            Q::WaveHeightM => matches!(look, L::Shading | L::Isolines),
            Q::WaveDirMeanFromDeg | Q::WaveDirPeakFromDeg => look == L::Arrows,
            Q::CurrentMps => matches!(look, L::Arrows | L::Shading),
            _ => false,
        }
}

fn is_vector(q: FieldQuantity) -> bool {
    matches!(q, FieldQuantity::WindMps | FieldQuantity::CurrentMps)
}

fn identity(m: &FieldMeta) -> String {
    format!("{}|{:?}|{:?}|{}", m.dataset, m.quantity, m.level, m.part)
}

fn check_meta(meta: &FieldMeta, data: &[Grid]) -> Result<(), HostError> {
    let d = &meta.dataset;
    if d.is_empty()
        || d.len() > 64
        || !d
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(invalid(
            "dataset: 1 to 64 ASCII letters, digits, '.', '-' or '_'",
        ));
    }
    if meta.part > 1 {
        return Err(invalid("part is 0 or 1"));
    }
    match meta.level {
        FieldLevel::HeightM(h) | FieldLevel::LevelHpa(h) if !h.is_finite() || h < 0.0 => {
            return Err(invalid(
                "level: a height or pressure must be a number, 0 or more",
            ));
        }
        FieldLevel::Sequence(0) => return Err(invalid("level: sequence starts at 1")),
        _ => {}
    }
    let t = &meta.valid_times_ms;
    if t.is_empty() || t.len() > MAX_TIME_STEPS {
        return Err(HostError::TooLarge);
    }
    if t.windows(2).any(|w| w[1] <= w[0]) {
        return Err(invalid("valid times must be strictly ascending"));
    }
    if t.len() != data.len() {
        return Err(invalid("one grid for each valid time"));
    }
    let values = if is_vector(meta.quantity) { 2 } else { 1 };
    let first = &data[0];
    for g in data {
        let a = g.area;
        if ![a.south_deg, a.west_deg, a.north_deg, a.east_deg]
            .iter()
            .all(|x| x.is_finite())
        {
            return Err(invalid("a grid area is not a number"));
        }
        if !(-90.0..=90.0).contains(&a.south_deg)
            || !(-90.0..=90.0).contains(&a.north_deg)
            || !(-180.0..=180.0).contains(&a.west_deg)
            || !(-180.0..=180.0).contains(&a.east_deg)
            || a.south_deg >= a.north_deg
            || a.west_deg >= a.east_deg
        {
            return Err(invalid(
                "a grid area is outside the globe, or south is not below north, or west is not below east",
            ));
        }
        if g.columns < 2 || g.rows < 2 {
            return Err(invalid("a grid needs at least 2 columns and 2 rows"));
        }
        let n = u64::from(g.columns) * u64::from(g.rows);
        if n > MAX_POINTS_PER_GRID {
            return Err(HostError::TooLarge);
        }
        if g.values.len() as u64 != n * values {
            return Err(invalid("values do not match columns and rows"));
        }
        if g.columns != first.columns
            || g.rows != first.rows
            || (
                g.area.south_deg,
                g.area.west_deg,
                g.area.north_deg,
                g.area.east_deg,
            ) != (
                first.area.south_deg,
                first.area.west_deg,
                first.area.north_deg,
                first.area.east_deg,
            )
        {
            return Err(invalid(
                "all grids of a field have the same area, columns and rows",
            ));
        }
    }
    Ok(())
}

fn at(g: &Grid, vector: bool, comp: usize, row: usize, col: usize) -> f32 {
    let n = g.columns as usize * g.rows as usize;
    let base = if vector { comp * n } else { 0 };
    g.values[base + row * g.columns as usize + col]
}

/// Bilinear in space; NaN outside the area or if a corner is NaN.
fn sample_grid(g: &Grid, vector: bool, comp: usize, lat: f64, lon: f64) -> f32 {
    let a = g.area;
    if lat < a.south_deg || lat > a.north_deg || lon < a.west_deg || lon > a.east_deg {
        return f32::NAN;
    }
    let x = (lon - a.west_deg) / (a.east_deg - a.west_deg) * f64::from(g.columns - 1);
    let y = (a.north_deg - lat) / (a.north_deg - a.south_deg) * f64::from(g.rows - 1);
    let (c0, r0) = (x.floor() as usize, y.floor() as usize);
    let (c1, r1) = (
        (c0 + 1).min(g.columns as usize - 1),
        (r0 + 1).min(g.rows as usize - 1),
    );
    let (fx, fy) = ((x - c0 as f64) as f32, (y - r0 as f64) as f32);
    let v = |r, c| at(g, vector, comp, r, c);
    let top = v(r0, c0) * (1.0 - fx) + v(r0, c1) * fx;
    let bottom = v(r1, c0) * (1.0 - fx) + v(r1, c1) * fx;
    top * (1.0 - fy) + bottom * fy
}

impl Stored {
    fn sample(&self, lat: f64, lon: f64, time_ms: i64, comp: usize) -> f32 {
        let t = &self.meta.valid_times_ms;
        let vector = is_vector(self.meta.quantity);
        if time_ms < t[0] || time_ms > t[t.len() - 1] {
            return f32::NAN;
        }
        let hi = t.partition_point(|&x| x < time_ms);
        if t[hi] == time_ms || hi == 0 {
            return sample_grid(&self.grids[hi], vector, comp, lat, lon);
        }
        let lo = hi - 1;
        let w = ((time_ms - t[lo]) as f64 / (t[hi] - t[lo]) as f64) as f32;
        let a = sample_grid(&self.grids[lo], vector, comp, lat, lon);
        let b = sample_grid(&self.grids[hi], vector, comp, lat, lon);
        a * (1.0 - w) + b * w
    }
}

impl FakeFields {
    pub fn new(plugin_id: &str, can_read_others: bool) -> FakeFields {
        FakeFields {
            me: plugin_id.to_string(),
            can_read_others,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// A field another plugin published, for a plugin that reads fields
    /// (needs `fields-read`). Returns its id.
    pub fn add_foreign(
        &self,
        publisher: &str,
        meta: FieldMeta,
        data: Vec<Grid>,
    ) -> Result<String, HostError> {
        check_meta(&meta, &data)?;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.next += 1;
        let id = format!("field-{}", g.next);
        g.fields.push(Stored {
            id: id.clone(),
            publisher: publisher.to_string(),
            meta,
            grids: data,
        });
        Ok(id)
    }

    fn visible(&self, s: &Stored) -> bool {
        s.publisher == self.me || self.can_read_others
    }

    pub fn list_fields(&self) -> Result<Vec<FieldInfo>, HostError> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        // Fields on the chart first, then the rest of their publisher and
        // source, then the newest run, then by id.
        let mut listed: Vec<&Stored> = g.fields.iter().filter(|s| self.visible(s)).collect();
        let drawn = |s: &Stored| g.shown.iter().any(|(id, _)| *id == s.id);
        let sources: Vec<(&str, &str)> = listed
            .iter()
            .filter(|s| drawn(s))
            .map(|s| (s.publisher.as_str(), s.meta.source.as_str()))
            .collect();
        listed.sort_by_key(|s| {
            (
                !drawn(s),
                !sources.contains(&(s.publisher.as_str(), s.meta.source.as_str())),
                std::cmp::Reverse(s.meta.run_time_ms),
                s.id.clone(),
            )
        });
        Ok(listed
            .into_iter()
            .map(|s| FieldInfo {
                id: s.id.clone(),
                publisher: s.publisher.clone(),
                meta: s.meta.clone(),
                area: s.grids[0].area,
                columns: s.grids[0].columns,
                rows: s.grids[0].rows,
                shown: drawn(s),
            })
            .collect())
    }

    pub fn publish(&self, meta: FieldMeta, data: Vec<Grid>) -> Result<String, HostError> {
        check_meta(&meta, &data)?;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mine = g.fields.iter().filter(|s| s.publisher == self.me).count();
        if mine >= MAX_FIELDS_PER_PLUGIN {
            return Err(HostError::TooLarge);
        }
        let key = identity(&meta);
        if g.fields
            .iter()
            .any(|s| s.publisher == self.me && identity(&s.meta) == key)
        {
            return Err(invalid("this field exists: use replace"));
        }
        g.next += 1;
        let id = format!("field-{}", g.next);
        g.log.push(PublishedField::new(&id, &meta, &data));
        g.fields.push(Stored {
            id: id.clone(),
            publisher: self.me.clone(),
            meta,
            grids: data,
        });
        Ok(id)
    }

    pub fn replace(&self, id: &str, meta: FieldMeta, data: Vec<Grid>) -> Result<(), HostError> {
        check_meta(&meta, &data)?;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let me = self.me.clone();
        let Some(s) = g
            .fields
            .iter_mut()
            .find(|s| s.id == id && s.publisher == me)
        else {
            return Err(invalid("no such field of yours"));
        };
        if identity(&s.meta) != identity(&meta) {
            return Err(invalid(
                "the identity (dataset, quantity, level, part) must stay the same",
            ));
        }
        let mut entry = PublishedField::new(id, &meta, &data);
        entry.replaced = true;
        s.meta = meta;
        s.grids = data;
        if let Some(e) = g.log.iter_mut().find(|e| e.id == id) {
            *e = entry;
        }
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), HostError> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = g.fields.len();
        g.fields.retain(|s| !(s.id == id && s.publisher == self.me));
        if g.fields.len() == before {
            return Err(invalid("no such field of yours"));
        }
        if let Some(e) = g.log.iter_mut().find(|e| e.id == id) {
            e.removed = true;
        }
        Ok(())
    }

    pub fn remove_dataset(&self, dataset: &str) -> Result<(), HostError> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.fields
            .retain(|s| !(s.meta.dataset == dataset && s.publisher == self.me));
        for e in g.log.iter_mut().filter(|e| e.dataset == dataset) {
            e.removed = true;
        }
        Ok(())
    }

    /// `fields.show`: the plugin's own fields, or with `fields-read` any,
    /// each with a look that fits.
    pub fn show(&self, list: Vec<FieldShow>) -> Result<(), WireError> {
        if list.len() > MAX_SHOWN_FIELDS {
            return Err(WireError::TooLarge);
        }
        let invalid = |t: &str| WireError::InvalidInput(t.into());
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for s in &list {
            let found = g.fields.iter().find(|f| f.id == s.field && self.visible(f));
            let Some(f) = found else {
                return Err(invalid("no such field of yours"));
            };
            if !look_fits(f.meta.quantity, s.look) {
                return Err(invalid("that look does not fit the field"));
            }
        }
        g.shown = list.into_iter().map(|s| (s.field, s.look)).collect();
        Ok(())
    }

    /// The fields on the chart, as the last `fields.show` asked.
    pub fn shown(&self) -> Vec<(String, LookName)> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.shown
            .iter()
            .filter(|(id, _)| g.fields.iter().any(|f| f.id == *id))
            .cloned()
            .collect()
    }

    /// Everything the plugin published, replaced or removed.
    pub fn published(&self) -> Vec<PublishedField> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.log.clone()
    }

    pub fn sample(
        &self,
        ids: &[String],
        points: &[LatLon],
        time_ms: i64,
    ) -> Result<Vec<Vec<f32>>, HostError> {
        if ids.len() > MAX_SAMPLE_FIELDS || points.len() > MAX_SAMPLE_POINTS {
            return Err(HostError::TooLarge);
        }
        for p in points {
            if !p.lat_deg.is_finite()
                || !p.lon_deg.is_finite()
                || !(-90.0..=90.0).contains(&p.lat_deg)
                || !(-180.0..=180.0).contains(&p.lon_deg)
            {
                return Err(invalid("a point is not on Earth"));
            }
        }
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for id in ids {
            let Some(s) = g.fields.iter().find(|s| &s.id == id && self.visible(s)) else {
                return Err(invalid(format!("no such field: {id}")));
            };
            // The other half of an antimeridian pair answers where this one
            // has no data.
            let key = |m: &FieldMeta| format!("{}|{:?}|{:?}", m.dataset, m.quantity, m.level);
            let sibling = g.fields.iter().find(|o| {
                o.id != s.id
                    && o.publisher == s.publisher
                    && o.meta.part != s.meta.part
                    && key(&o.meta) == key(&s.meta)
            });
            let comps = if is_vector(s.meta.quantity) { 2 } else { 1 };
            let mut row = Vec::new();
            for p in points {
                for comp in 0..comps {
                    let mut v = s.sample(p.lat_deg, p.lon_deg, time_ms, comp);
                    if v.is_nan()
                        && let Some(o) = sibling
                    {
                        v = o.sample(p.lat_deg, p.lon_deg, time_ms, comp);
                    }
                    row.push(v);
                }
            }
            out.push(row);
        }
        Ok(out)
    }

    pub fn read_grid(
        &self,
        id: &str,
        area: Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<GridSet, HostError> {
        if ![area.south_deg, area.west_deg, area.north_deg, area.east_deg]
            .iter()
            .all(|x| x.is_finite())
            || area.south_deg > area.north_deg
            || area.west_deg > area.east_deg
            || from_ms > to_ms
        {
            return Err(invalid("a bad area or times (from above to)"));
        }
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = g.fields.iter().find(|s| s.id == id && self.visible(s)) else {
            return Err(invalid(format!("no such field: {id}")));
        };
        let t = &s.meta.valid_times_ms;
        let mut picked: Vec<usize> = (0..t.len())
            .filter(|&i| t[i] >= from_ms && t[i] <= to_ms)
            .collect();
        if let Some(i) = (0..t.len()).rev().find(|&i| t[i] <= from_ms) {
            picked.push(i);
        }
        if let Some(i) = (0..t.len()).find(|&i| t[i] >= to_ms) {
            picked.push(i);
        }
        picked.sort_unstable();
        picked.dedup();
        let f = &s.grids[0];
        let (cols, rows) = (f.columns as i64, f.rows as i64);
        let dx = (f.area.east_deg - f.area.west_deg) / (cols - 1) as f64;
        let dy = (f.area.north_deg - f.area.south_deg) / (rows - 1) as f64;
        let c_lo = ((area.west_deg - f.area.west_deg) / dx - 1e-9).ceil() as i64 - 1;
        let c_hi = ((area.east_deg - f.area.west_deg) / dx + 1e-9).floor() as i64 + 1;
        let r_lo = ((f.area.north_deg - area.north_deg) / dy - 1e-9).ceil() as i64 - 1;
        let r_hi = ((f.area.north_deg - area.south_deg) / dy + 1e-9).floor() as i64 + 1;
        let (mut c_lo, mut c_hi) = (c_lo.max(0), c_hi.min(cols - 1));
        let (mut r_lo, mut r_hi) = (r_lo.max(0), r_hi.min(rows - 1));
        if c_lo > c_hi || r_lo > r_hi {
            return Err(invalid("the area does not touch the field"));
        }
        if c_hi == c_lo {
            if c_hi < cols - 1 {
                c_hi += 1
            } else {
                c_lo -= 1
            }
        }
        if r_hi == r_lo {
            if r_hi < rows - 1 {
                r_hi += 1
            } else {
                r_lo -= 1
            }
        }
        let vector = is_vector(s.meta.quantity);
        let new_area = Bbox {
            west_deg: f.area.west_deg + c_lo as f64 * dx,
            east_deg: f.area.west_deg + c_hi as f64 * dx,
            north_deg: f.area.north_deg - r_lo as f64 * dy,
            south_deg: f.area.north_deg - r_hi as f64 * dy,
        };
        let grids = picked
            .iter()
            .map(|&i| {
                let src = &s.grids[i];
                let mut values = Vec::new();
                for comp in 0..if vector { 2 } else { 1 } {
                    for r in r_lo..=r_hi {
                        for c in c_lo..=c_hi {
                            values.push(at(src, vector, comp, r as usize, c as usize));
                        }
                    }
                }
                Grid {
                    area: new_area,
                    columns: (c_hi - c_lo + 1) as u32,
                    rows: (r_hi - r_lo + 1) as u32,
                    values,
                }
            })
            .collect();
        Ok(GridSet {
            run_time_ms: s.meta.run_time_ms,
            valid_times_ms: picked.iter().map(|&i| t[i]).collect(),
            grids,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(dataset: &str, steps: i64) -> FieldMeta {
        FieldMeta {
            dataset: dataset.into(),
            quantity: FieldQuantity::WindMps,
            level: FieldLevel::HeightM(10.0),
            part: 0,
            run_time_ms: 5,
            valid_times_ms: (0..steps).map(|i| i * 1000).collect(),
            source: "test".into(),
        }
    }

    fn grids(n: usize) -> Vec<Grid> {
        let area = Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 1.0,
            east_deg: 1.0,
        };
        (0..n)
            .map(|_| Grid {
                area,
                columns: 2,
                rows: 2,
                values: vec![0.0; 8],
            })
            .collect()
    }

    #[test]
    fn the_log_follows_replace_and_remove_dataset() {
        let f = FakeFields::new("me", false);
        let id = f.publish(meta("a", 1), grids(1)).unwrap();
        f.publish(meta("b", 1), grids(1)).unwrap();
        f.add_foreign("other", meta("c", 1), grids(1)).unwrap();
        f.replace(&id, meta("a", 2), grids(2)).unwrap();
        f.remove_dataset("b").unwrap();
        let p = f.published();
        assert_eq!(p.len(), 2, "a foreign field is not listed");
        assert!(p[0].replaced && !p[0].removed);
        assert_eq!(p[0].grid_shapes, [(2, 2), (2, 2)]);
        assert_eq!(p[0].value_count, 16);
        assert_eq!(p[0].valid_times_ms, [0, 1000]);
        assert!(p[1].removed && !p[1].replaced);
    }

    #[test]
    fn anothers_field_is_shown_only_with_the_permission_to_read_it() {
        for can in [false, true] {
            let f = FakeFields::new("me", can);
            let id = f.add_foreign("other", meta("c", 1), grids(1)).unwrap();
            let got = f.show(vec![FieldShow {
                field: id.clone(),
                look: LookName::Numbers,
            }]);
            if can {
                assert_eq!(got, Ok(()));
                assert_eq!(f.shown(), [(id, LookName::Numbers)]);
            } else {
                assert_eq!(
                    got,
                    Err(WireError::InvalidInput("no such field of yours".into()))
                );
                assert!(f.shown().is_empty());
            }
        }
    }
}
