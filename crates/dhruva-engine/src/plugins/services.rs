// SPDX-License-Identifier: GPL-3.0-or-later

//! Host services that need no outside world (plan Task 10): settings
//! validation, log text, the data-folder quota scan, and the navigation
//! reads. Everything here is pure or reads through [`NavSource`]; nothing
//! takes the engine's `core` lock or waits for a host.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use dhruva_plugin_protocol::{
    ActiveRoute, FollowStatus, HostError, LatLon, MAX_LABEL_CHARS, MAX_LISTED, MAX_MARKS_IN_BOX,
    MAX_READ_POINTS, MAX_SETTINGS_BYTES, MAX_TEXT_FIELD_CHARS, MAX_TRACKS_PAGE, MarkData, Reply,
    Request, RouteData, RouteSummary, TrackData, TrackInfo,
};
use serde_json::{Map, Value};

use super::lock;
use super::package::is_invisible;
use crate::variation::VariationSource;

// ---------------------------------------------------------------- settings

/// Most fields in a settings schema (spec §6.6).
pub const MAX_SCHEMA_FIELDS: usize = 200;
/// Deepest nesting of a schema or a values document.
pub const MAX_SETTINGS_DEPTH: usize = 8;
/// Longest array of settings values, and longest list of choices.
const MAX_ARRAY_LEN: usize = 1000;
const MAX_ENUM_LEN: usize = 256;
const MAX_FIELD_NAME: usize = 128;
/// `x-unit` values (spec §9.7).
const UNITS: [&str; 7] = ["nm", "kn", "deg_true", "m", "hPa", "degC", "h"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Scalar {
    Bool,
    Int,
    Num,
    Str,
}

#[derive(Debug, Clone)]
struct Rules {
    scalar: Scalar,
    choices: Option<Vec<Value>>,
    min: Option<f64>,
    max: Option<f64>,
    multiple: Option<f64>,
}

#[derive(Debug, Clone)]
struct Field {
    /// `Some` for an array: the rules for its items.
    array_of: Option<Rules>,
    rules: Rules,
    default: Option<Value>,
}

struct Schema {
    fields: BTreeMap<String, Field>,
}

fn depth(v: &Value, limit: usize) -> usize {
    // Bounded: stops descending past `limit`, so a hostile document costs
    // at most `limit + 1` levels of stack.
    fn go(v: &Value, d: usize, limit: usize) -> usize {
        if d > limit {
            return d;
        }
        match v {
            Value::Array(a) => a.iter().map(|x| go(x, d + 1, limit)).max().unwrap_or(d),
            Value::Object(o) => o.values().map(|x| go(x, d + 1, limit)).max().unwrap_or(d),
            _ => d,
        }
    }
    go(v, 1, limit)
}

fn parse_doc(text: &str, what: &str) -> Result<Value, String> {
    if text.len() > MAX_SETTINGS_BYTES {
        return Err(format!(
            "The {what} is too big: {} KiB, limit {} KiB",
            text.len().div_ceil(1024),
            MAX_SETTINGS_BYTES / 1024
        ));
    }
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("The {what} is not valid JSON: {e}"))?;
    if depth(&v, MAX_SETTINGS_DEPTH) > MAX_SETTINGS_DEPTH {
        return Err(format!(
            "The {what} nests deeper than {MAX_SETTINGS_DEPTH} levels"
        ));
    }
    Ok(v)
}

fn only_keys(o: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    for k in o.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("{what}: unknown keyword {k:?}"));
        }
    }
    Ok(())
}

fn plain_text(v: &Value, what: &str) -> Result<(), String> {
    match v {
        Value::String(s)
            if s.chars().count() <= MAX_TEXT_FIELD_CHARS
                && !s.chars().any(|c| c.is_control() || is_invisible(c)) =>
        {
            Ok(())
        }
        _ => Err(format!("{what} must be short plain text")),
    }
}

fn number(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64()
        .filter(|f| f.is_finite())
        .ok_or_else(|| format!("{what} must be a number"))
}

fn scalar_of(name: &str) -> Option<Scalar> {
    Some(match name {
        "boolean" => Scalar::Bool,
        "integer" => Scalar::Int,
        "number" => Scalar::Num,
        "string" => Scalar::Str,
        _ => return None,
    })
}

fn scalar_of_value(v: &Value) -> Option<Scalar> {
    Some(match v {
        Value::Bool(_) => Scalar::Bool,
        Value::Number(n) if n.is_i64() || n.is_u64() => Scalar::Int,
        Value::Number(_) => Scalar::Num,
        Value::String(_) => Scalar::Str,
        _ => return None,
    })
}

/// The rules in an object (a field, or the `items` of an array).
fn parse_rules(o: &Map<String, Value>, what: &str, in_array: bool) -> Result<Rules, String> {
    let choices = match o.get("enum") {
        None => None,
        Some(Value::Array(a)) if !a.is_empty() && a.len() <= MAX_ENUM_LEN => {
            for (i, x) in a.iter().enumerate() {
                if scalar_of_value(x).is_none() {
                    return Err(format!(
                        "{what}: a choice must be a boolean, number or text"
                    ));
                }
                if let Value::String(_) = x {
                    plain_text(x, &format!("{what}: a choice"))?;
                }
                if a[..i].contains(x) {
                    return Err(format!("{what}: a choice is listed twice"));
                }
            }
            Some(a.clone())
        }
        Some(_) => {
            return Err(format!(
                "{what}: enum must list 1 to {MAX_ENUM_LEN} choices"
            ));
        }
    };
    let scalar = match o.get("type") {
        Some(Value::String(t)) => match scalar_of(t) {
            Some(s) => s,
            None if t == "array" && !in_array => {
                return Err(format!("{what}: an array of arrays is not allowed"));
            }
            None => return Err(format!("{what}: type {t:?} is not supported")),
        },
        Some(_) => return Err(format!("{what}: type must be text")),
        None => match &choices {
            // An enum alone: the type of its choices.
            Some(c) => {
                let first = scalar_of_value(&c[0]).ok_or("bad choice")?;
                if c.iter().all(|x| scalar_of_value(x) == Some(first)) {
                    first
                } else {
                    return Err(format!("{what}: choices must all have one type"));
                }
            }
            None => return Err(format!("{what}: no type")),
        },
    };
    let numeric = matches!(scalar, Scalar::Int | Scalar::Num);
    let get_num = |k: &str| -> Result<Option<f64>, String> {
        match o.get(k) {
            None => Ok(None),
            Some(_) if !numeric => Err(format!("{what}: {k} is for numbers")),
            Some(v) => number(v, &format!("{what}: {k}")).map(Some),
        }
    };
    let (min, max, multiple) = (
        get_num("minimum")?,
        get_num("maximum")?,
        get_num("multipleOf")?,
    );
    if let (Some(a), Some(b)) = (min, max)
        && a > b
    {
        return Err(format!("{what}: minimum is above maximum"));
    }
    if multiple.is_some_and(|m| m <= 0.0) {
        return Err(format!("{what}: multipleOf must be above zero"));
    }
    if let Some(u) = o.get("x-unit") {
        if !numeric {
            return Err(format!("{what}: x-unit is for numbers"));
        }
        match u.as_str() {
            Some(u) if UNITS.contains(&u) => {}
            _ => {
                return Err(format!(
                    "{what}: x-unit must be one of {}",
                    UNITS.join(", ")
                ));
            }
        }
    }
    let rules = Rules {
        scalar,
        choices,
        min,
        max,
        multiple,
    };
    // Every listed choice must itself pass the other rules.
    if let Some(c) = &rules.choices {
        for x in c {
            check_scalar(&rules, x, what).map_err(|e| format!("{e} (a listed choice)"))?;
        }
    }
    Ok(rules)
}

fn parse_field(name: &str, v: &Value) -> Result<Field, String> {
    let what = format!("field {name:?}");
    let o = v
        .as_object()
        .ok_or_else(|| format!("{what} must be an object"))?;
    only_keys(
        o,
        &[
            "type",
            "enum",
            "items",
            "title",
            "description",
            "default",
            "minimum",
            "maximum",
            "multipleOf",
            "x-unit",
        ],
        &what,
    )?;
    for k in ["title", "description"] {
        if let Some(t) = o.get(k) {
            plain_text(t, &format!("{what}: {k}"))?;
        }
    }
    let is_array = o.get("type").and_then(Value::as_str) == Some("array");
    let field = if is_array {
        for k in ["enum", "minimum", "maximum", "multipleOf", "x-unit"] {
            if o.contains_key(k) {
                return Err(format!("{what}: {k} goes in items"));
            }
        }
        let items = o
            .get("items")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{what}: an array needs items"))?;
        only_keys(
            items,
            &[
                "type",
                "enum",
                "title",
                "description",
                "minimum",
                "maximum",
                "multipleOf",
                "x-unit",
            ],
            &format!("{what} items"),
        )?;
        let item_rules = parse_rules(items, &format!("{what} items"), true)?;
        Field {
            array_of: Some(item_rules.clone()),
            rules: item_rules,
            default: None,
        }
    } else {
        if o.contains_key("items") {
            return Err(format!("{what}: items is for arrays"));
        }
        Field {
            array_of: None,
            rules: parse_rules(o, &what, false)?,
            default: None,
        }
    };
    let mut field = field;
    if let Some(d) = o.get("default") {
        field.default =
            Some(check_field(&field, d, &what).map_err(|e| format!("{e} (the default)"))?);
    }
    Ok(field)
}

fn parse_schema(text: &str) -> Result<Schema, String> {
    let v = parse_doc(text, "settings schema")?;
    let o = v
        .as_object()
        .ok_or("The settings schema must be an object")?;
    only_keys(
        o,
        &["type", "title", "description", "properties"],
        "The settings schema",
    )?;
    if o.get("type").and_then(Value::as_str) != Some("object") {
        return Err("The settings schema must have type \"object\"".into());
    }
    for k in ["title", "description"] {
        if let Some(t) = o.get(k) {
            plain_text(t, &format!("the schema's {k}"))?;
        }
    }
    let props = match o.get("properties") {
        None => {
            return Ok(Schema {
                fields: BTreeMap::new(),
            });
        }
        Some(p) => p.as_object().ok_or("properties must be an object")?,
    };
    if props.len() > MAX_SCHEMA_FIELDS {
        return Err(format!(
            "The settings schema has {} fields, limit {MAX_SCHEMA_FIELDS}",
            props.len()
        ));
    }
    let mut fields = BTreeMap::new();
    for (name, f) in props {
        if name.is_empty()
            || name.len() > MAX_FIELD_NAME
            || name.chars().any(|c| c.is_control() || is_invisible(c))
        {
            return Err(format!("bad field name {name:?}"));
        }
        fields.insert(name.clone(), parse_field(name, f)?);
    }
    Ok(Schema { fields })
}

fn multiple_ok(v: f64, m: f64) -> bool {
    let q = v / m;
    (q - q.round()).abs() <= 1e-9 * q.abs().max(1.0)
}

fn check_scalar(r: &Rules, v: &Value, what: &str) -> Result<(), String> {
    match r.scalar {
        Scalar::Bool if v.is_boolean() => {}
        Scalar::Str => plain_text(v, what).map_err(|_| format!("{what} must be short text"))?,
        Scalar::Int if v.is_i64() || v.is_u64() => {}
        Scalar::Num if v.is_number() => {}
        Scalar::Bool => return Err(format!("{what} must be true or false")),
        Scalar::Int => return Err(format!("{what} must be a whole number")),
        Scalar::Num => return Err(format!("{what} must be a number")),
    }
    if let Some(f) = v.as_f64() {
        if r.min.is_some_and(|m| f < m) {
            return Err(format!("{what} is below {}", r.min.unwrap_or_default()));
        }
        if r.max.is_some_and(|m| f > m) {
            return Err(format!("{what} is above {}", r.max.unwrap_or_default()));
        }
        if let Some(m) = r.multiple
            && !multiple_ok(f, m)
        {
            return Err(format!("{what} is not a multiple of {m}"));
        }
    }
    if let Some(c) = &r.choices
        && !c.contains(v)
    {
        return Err(format!("{what} is not one of the choices"));
    }
    Ok(())
}

fn check_field(f: &Field, v: &Value, what: &str) -> Result<Value, String> {
    match &f.array_of {
        None => check_scalar(&f.rules, v, what).map(|()| v.clone()),
        Some(item) => {
            let a = v
                .as_array()
                .ok_or_else(|| format!("{what} must be a list"))?;
            if a.len() > MAX_ARRAY_LEN {
                return Err(format!("{what} has more than {MAX_ARRAY_LEN} entries"));
            }
            for x in a {
                check_scalar(item, x, what)?;
            }
            Ok(v.clone())
        }
    }
}

/// Check that a settings schema is acceptable (the JSON Schema subset of
/// spec §9.7, at most 64 KiB, 200 fields, 8 levels deep).
pub fn check_schema(schema: &str) -> Result<(), String> {
    parse_schema(schema).map(|_| ())
}

/// Check settings `values` (a JSON object) against `schema` and return the
/// normalised document: every field of the schema that has a value or a
/// default, nothing else. Unknown fields are refused, not dropped.
pub fn validate_settings(schema: &str, values: &str) -> Result<String, String> {
    let schema = parse_schema(schema)?;
    let v = parse_doc(values, "settings")?;
    let o = v.as_object().ok_or("The settings must be an object")?;
    for k in o.keys() {
        if !schema.fields.contains_key(k) {
            return Err(format!("Unknown setting {k:?}"));
        }
    }
    let mut out = Map::new();
    for (name, f) in &schema.fields {
        let what = format!("Setting {name:?}");
        match o.get(name) {
            Some(v) => {
                out.insert(name.clone(), check_field(f, v, &what)?);
            }
            None => {
                if let Some(d) = &f.default {
                    out.insert(name.clone(), d.clone());
                }
            }
        }
    }
    let text = serde_json::to_string(&Value::Object(out)).map_err(|e| e.to_string())?;
    if text.len() > MAX_SETTINGS_BYTES {
        return Err("The settings are too big".into());
    }
    Ok(text)
}

// ---------------------------------------------------------------- log

/// Longest log line text, in bytes (spec §6.6: plugin text is untrusted).
pub const LOG_LINE_BYTES: usize = 1024;
/// Most log lines a plugin may write in a second.
pub const LOG_LINES_PER_SECOND: u32 = 100;

/// Plugin log text as one safe line: at most [`LOG_LINE_BYTES`] bytes (cut
/// on a character boundary), and every control character, line break and
/// invisible format character (the same set the install screen strips)
/// replaced by a space, so a plugin cannot write a line that looks like
/// another's, or reorder what a person reads.
pub fn clean_log_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(LOG_LINE_BYTES));
    for c in s.chars().map(plain_char) {
        if out.len() + c.len_utf8() > LOG_LINE_BYTES {
            break;
        }
        out.push(c);
    }
    out
}

/// One character of untrusted text as it may be shown: a control character,
/// line break or invisible format (bidi) character becomes a space.
pub fn plain_char(c: char) -> char {
    if c.is_control() || is_invisible(c) {
        ' '
    } else {
        c
    }
}

/// Untrusted text as plain one-line text, with no limit on length (the
/// caller cuts it): the strip of [`clean_log_text`] for panels and notices.
pub fn strip_text(s: &str) -> String {
    s.chars().map(plain_char).collect()
}

/// The count of log lines in the current second, for one plugin.
#[derive(Debug, Default)]
pub struct LogGate {
    start: Option<Duration>,
    count: u32,
    dropped: u32,
}

/// What the gate says about one line.
#[derive(Debug, PartialEq, Eq)]
pub struct LogAdmit {
    /// Lines dropped in the second that just ended, to be told once.
    pub summary: Option<u32>,
    /// Write this line.
    pub write: bool,
}

impl LogGate {
    /// A new second starts if the old one is over: the count restarts and
    /// the number of lines dropped in the old one is returned.
    fn roll(&mut self, now: Duration) -> Option<u32> {
        match self.start {
            Some(t) if now.saturating_sub(t) < Duration::from_secs(1) => None,
            _ => {
                self.start = Some(now);
                self.count = 0;
                let dropped = std::mem::take(&mut self.dropped);
                (dropped > 0).then_some(dropped)
            }
        }
    }

    /// One line arrives at `now`.
    pub fn admit(&mut self, now: Duration) -> LogAdmit {
        let summary = self.roll(now);
        if self.count < LOG_LINES_PER_SECOND {
            self.count += 1;
            LogAdmit {
                summary,
                write: true,
            }
        } else {
            self.dropped += 1;
            LogAdmit {
                summary,
                write: false,
            }
        }
    }

    /// The second is over and nothing was logged since: tell what was
    /// dropped, once.
    pub fn flush(&mut self, now: Duration) -> Option<u32> {
        if self.dropped == 0 {
            return None;
        }
        self.roll(now)
    }
}

// ---------------------------------------------------------------- quota

/// Most directory entries a measuring of a data folder looks at (the 5-second
/// scan, the count when a folder opens, a download's first count, the size
/// shown on the plugin's page): twice [`MAX_ENTRIES`](super::storage::MAX_ENTRIES),
/// so a folder that got past the cap another way (a restore, a copy) is still
/// measured whole. Only a folder past this counts as over.
pub use super::storage::MEASURE_MAX_ENTRIES as SCAN_MAX_ENTRIES;
/// Deepest folder a scan enters.
pub const SCAN_MAX_DEPTH: usize = 16;
/// How often the data folder is measured.
pub const SCAN_EVERY: Duration = Duration::from_secs(5);

/// What a scan found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scan {
    pub bytes: u64,
    /// Files and folders seen (a running download's `.part` left out).
    pub entries: u64,
    /// False if a limit stopped it, or something could not be read.
    pub complete: bool,
}

/// Size of a plugin's folder as the quota counts it: each plain file's bytes
/// plus 4 KiB (`ENTRY_BYTES`), the same rule as the storage service. Links
/// and other things are not followed and not counted. Stops after
/// `max_entries` entries or below `max_depth` levels (then `complete` is
/// false).
pub fn scan_folder(dir: &Path, max_entries: usize, max_depth: usize) -> Scan {
    scan_folder_skipping(dir, max_entries, max_depth, &[])
}

/// [`scan_folder`], leaving out the files of `skip` (names directly in
/// `dir`): the `.part` files of the broker's running downloads, which count
/// themselves in the quota cell while they grow.
pub fn scan_folder_skipping(
    dir: &Path,
    max_entries: usize,
    max_depth: usize,
    skip: &[String],
) -> Scan {
    let mut bytes = 0u64;
    let mut seen = 0usize;
    let mut entries = 0u64;
    let mut complete = true;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((d, level)) = stack.pop() {
        let rd = match std::fs::read_dir(&d) {
            Ok(rd) => rd,
            // A folder that is not there holds nothing.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                complete = false;
                continue;
            }
        };
        for e in rd {
            seen += 1;
            if seen > max_entries {
                return Scan {
                    bytes,
                    entries,
                    complete: false,
                };
            }
            let Ok(e) = e else {
                complete = false;
                continue;
            };
            let md = match std::fs::symlink_metadata(e.path()) {
                Ok(md) => md,
                // Removed since it was listed: it holds nothing.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    complete = false;
                    continue;
                }
            };
            if md.is_dir() {
                entries += 1;
                if level + 1 < max_depth {
                    stack.push((e.path(), level + 1));
                } else {
                    complete = false;
                }
            } else if level == 0 && skip.iter().any(|n| e.file_name() == n.as_str()) {
                // A running download's own file: it is counted as it grows.
            } else if md.is_file() {
                entries += 1;
                bytes = bytes
                    .saturating_add(md.len())
                    .saturating_add(super::storage::ENTRY_BYTES);
            }
        }
    }
    Scan {
        bytes,
        entries,
        complete,
    }
}

/// One plugin's quota: what the last scan said (`over`) and the one count
/// the storage service and the broker's downloads share.
///
/// The count is `stored` (what the plugin's files hold, bytes plus 4 KiB per
/// file) plus `reserved` (bytes writes and downloads in flight are about to
/// add). Every admission and every settling happens under one lock, so a
/// storage write and a download can never both fit into the same room.
#[derive(Debug, Default)]
pub struct QuotaCell {
    over: AtomicBool,
    busy: AtomicBool,
    hold: std::sync::Mutex<Hold>,
    /// Test hook: runs once, after a measuring of the folder and before its
    /// result is used.
    #[cfg(feature = "test-hooks")]
    mid_scan: MidScan,
}

#[cfg(feature = "test-hooks")]
#[derive(Default)]
struct MidScan(std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>>);

#[cfg(feature = "test-hooks")]
impl std::fmt::Debug for MidScan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MidScan")
    }
}

#[derive(Debug, Default)]
struct Hold {
    /// What the files hold; `None` until counted.
    stored: Option<u64>,
    /// Files and folders in the data folder (what the entry cap counts);
    /// `None` until counted. A download in flight holds one entry here from
    /// its start, so two cannot take the last place together.
    entries: Option<u64>,
    /// Bytes held back for writes and downloads in flight.
    reserved: u64,
    /// How many `storage::Folder`s are open on this count. One keeps `stored`
    /// right (it is not measured again). An old run's can still be alive
    /// (held by a stuck job) when the next run opens its own: counted, so
    /// the old one closing never switches off the new one's.
    folders: u32,
    /// Bumped by every change of `stored` or `reserved`: a measuring that
    /// ran while it moved is old.
    version: u64,
}

/// What one plain file costs in the count.
fn cost(size: Option<u64>) -> u64 {
    size.map_or(0, |n| n.saturating_add(super::storage::ENTRY_BYTES))
}

impl QuotaCell {
    /// A scan is not running: claim the right to start one.
    pub fn begin(&self) -> bool {
        !self.busy.swap(true, Ordering::AcqRel)
    }

    pub fn finish(&self, scan: Scan, limit_bytes: u64) {
        // A scan that could not finish counts as over: fail safe.
        self.over.store(
            !scan.complete || scan.bytes > limit_bytes,
            Ordering::Release,
        );
        self.busy.store(false, Ordering::Release);
    }

    /// The scan could not be started: no change, try again.
    pub fn abort(&self) {
        self.busy.store(false, Ordering::Release);
    }

    pub fn over(&self) -> bool {
        self.over.load(Ordering::Acquire)
    }

    fn hold(&self) -> std::sync::MutexGuard<'_, Hold> {
        self.hold.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the plugin's files hold now, as counted (0 until counted).
    pub fn stored(&self) -> u64 {
        self.hold().stored.unwrap_or(0)
    }

    /// Test hook: `f` runs once, after the next measuring of the folder and
    /// before its result is used (to land a download in that gap).
    #[cfg(feature = "test-hooks")]
    pub fn set_mid_scan_hook(&self, f: Arc<dyn Fn() + Send + Sync>) {
        *self.mid_scan.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn fire_mid_scan(&self) {
        #[cfg(feature = "test-hooks")]
        {
            let f = self
                .mid_scan
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(f) = f {
                f();
            }
        }
    }

    /// Measures the folder with `measure` (bytes counted; `None`: it could
    /// not be measured) and keeps the result as the count, unless a change
    /// went in meanwhile: then it measures again (three tries), and the
    /// larger of the last measure and the count is kept. `attach`: a
    /// `Folder` is open, which keeps the count right from now on.
    /// `Ok` also when the count is right already and nothing was measured.
    fn count_with(
        &self,
        attach: bool,
        mut measure: impl FnMut() -> Option<(u64, u64)>,
    ) -> Result<(), ()> {
        for try_no in 0..3 {
            let seen = {
                let h = self.hold();
                if !attach && (h.folders > 0 || (h.reserved > 0 && h.stored.is_some())) {
                    return Ok(());
                }
                h.version
            };
            let n = measure();
            self.fire_mid_scan();
            let mut h = self.hold();
            if !attach && (h.folders > 0 || h.reserved > 0) {
                // Theirs is the count.
                return Ok(());
            }
            let last = try_no == 2;
            if h.version == seen || last {
                let Some(n) = n else { return Err(()) };
                // After the last try, a change may have gone in unseen by
                // the measure: never count less than we hold.
                let (n, entries) = if h.version == seen {
                    n
                } else {
                    (
                        n.0.max(h.stored.unwrap_or(0)),
                        n.1.max(h.entries.unwrap_or(0)),
                    )
                };
                h.stored = Some(n);
                h.entries = Some(entries);
                if attach {
                    h.folders += 1;
                }
                h.version += 1;
                return Ok(());
            }
        }
        Err(())
    }

    /// A `Folder` opened: `measure` counts the folder, and from now on the
    /// `Folder` keeps the count.
    ///
    /// `measure` gives the bytes and the entries (files plus folders).
    pub fn count_folder(&self, measure: impl FnMut() -> Option<(u64, u64)>) {
        // Not measurable: full, fail safe.
        let mut measure = measure;
        let _ = self.count_with(true, || {
            Some(measure().unwrap_or((u64::MAX / 2, u64::MAX / 2)))
        });
    }

    /// A `Folder` is gone: once none is left open the count is measured
    /// again when needed.
    pub fn folder_closed(&self) {
        let mut h = self.hold();
        h.folders = h.folders.saturating_sub(1);
    }

    /// Makes sure the files are counted before a download is admitted. With
    /// a `Folder` open its count is right. Without one, and with nothing in
    /// flight, the folder is measured here (the `.part` files of `skip` are
    /// other downloads' own and count in `reserved`). `Err`: the folder is
    /// too big to measure, which counts as full.
    pub fn ensure_counted(&self, dir: &Path, skip: &[String]) -> Result<(), HostError> {
        self.count_with(false, || {
            let scan = scan_folder_skipping(dir, SCAN_MAX_ENTRIES, SCAN_MAX_DEPTH, skip);
            scan.complete.then_some((scan.bytes, scan.entries))
        })
        .map_err(|()| HostError::TooLarge)
    }

    /// Files and folders in the data folder now, as counted (0 until
    /// counted).
    pub fn entries(&self) -> u64 {
        self.hold().entries.unwrap_or(0)
    }

    /// The most files and folders a data folder may hold.
    pub fn max_entries(&self) -> u64 {
        super::storage::MAX_ENTRIES as u64
    }

    /// Takes `n` more places in the data folder for a change about to be
    /// made: false (nothing taken) if that would pass [`max_entries`]
    /// (`Self::max_entries`). Give back what was not used with
    /// [`entries_delta`](Self::entries_delta).
    pub fn try_add_entries(&self, n: u64) -> bool {
        let cap = self.max_entries();
        let mut h = self.hold();
        let now = h.entries.unwrap_or(0);
        if now.saturating_add(n) > cap {
            return false;
        }
        h.entries = Some(now + n);
        h.version += 1;
        true
    }

    /// The count of entries moves by `d` (a change made, or a place taken
    /// that was not needed).
    pub fn entries_delta(&self, d: i64) {
        let mut h = self.hold();
        if let Some(n) = h.entries {
            h.entries = Some(if d < 0 {
                n.saturating_sub(d.unsigned_abs())
            } else {
                n.saturating_add(d as u64)
            });
        }
        h.version += 1;
    }

    /// What the files hold and what is held, read together.
    pub fn used(&self) -> (u64, u64) {
        let h = self.hold();
        (h.stored.unwrap_or(0), h.reserved)
    }

    /// Hold back `n` more bytes: false (and nothing held) if what the files
    /// hold, plus what is held, plus `n` would pass `limit`.
    pub fn reserve(&self, n: u64, limit: u64) -> bool {
        let mut h = self.hold();
        let all = h
            .stored
            .unwrap_or(0)
            .saturating_add(h.reserved)
            .saturating_add(n);
        if all > limit {
            return false;
        }
        h.reserved += n;
        h.version += 1;
        true
    }

    /// Gives back `n` held bytes, nothing written.
    pub fn release(&self, n: u64) {
        let mut h = self.hold();
        h.reserved = h.reserved.saturating_sub(n);
        h.version += 1;
    }

    /// A change ended, whatever way: `held` bytes are given back and the
    /// count follows the disk. `before` and `after` are the size of the one
    /// file that changed (`None`: not there), as the disk says.
    pub fn settle(&self, held: u64, before: Option<u64>, after: Option<u64>) {
        let mut h = self.hold();
        h.reserved = h.reserved.saturating_sub(held);
        h.version += 1;
        if let Some(s) = h.stored {
            h.stored = Some(s.saturating_sub(cost(before)).saturating_add(cost(after)));
        }
    }

    /// Bytes held back for writes and downloads in flight.
    pub fn reserved(&self) -> u64 {
        self.hold().reserved
    }

    /// The plugin starts again: what the last scan said is old.
    pub fn clear(&self) {
        self.over.store(false, Ordering::Release);
    }
}

// ---------------------------------------------------------------- navigation

/// The active route as the engine publishes it when it changes.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveInfo {
    pub id: String,
    pub name: String,
    pub legs: u32,
    pub length_nm: f64,
    pub points: Vec<LatLon>,
}

/// What the engine publishes for plugins outside its `core` lock: the
/// active route, the variation setting, and the date of the latest device
/// fix. Written where `core` changes them (a few instructions each), read
/// by the plugin threads.
#[derive(Default)]
pub struct NavPub {
    s: Mutex<NavPubInner>,
    /// Test hook: every plugin read takes this many extra milliseconds.
    delay_ms: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct NavPubInner {
    active: Option<Arc<ActiveInfo>>,
    /// The route a man-overboard press suspended.
    suspended: Option<Arc<ActiveInfo>>,
    var_source: Option<VariationSource>,
    device_time: Option<DateTime<Utc>>,
}

impl NavPub {
    /// Test hook: make every plugin read slow.
    #[doc(hidden)]
    pub fn set_test_delay_ms(&self, ms: u64) {
        self.delay_ms.store(ms, Ordering::Relaxed);
    }

    /// Where the test delay is spent (nothing, normally).
    pub(crate) fn test_delay(&self) {
        let ms = self.delay_ms.load(Ordering::Relaxed);
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    pub fn set_active(&self, a: Option<ActiveInfo>) {
        lock(&self.s).active = a.map(Arc::new);
    }

    /// A MOB press took the route out of following.
    pub fn suspend_active(&self) {
        let mut s = lock(&self.s);
        s.suspended = s.active.take();
    }

    pub fn resume_active(&self) {
        let mut s = lock(&self.s);
        s.active = s.suspended.take();
    }

    /// The route a MOB press suspended, as restored at start.
    pub fn set_suspended(&self, a: Option<ActiveInfo>) {
        lock(&self.s).suspended = a.map(Arc::new);
    }

    pub fn drop_suspended(&self) {
        lock(&self.s).suspended = None;
    }

    pub fn active(&self) -> Option<Arc<ActiveInfo>> {
        lock(&self.s).active.clone()
    }

    pub fn set_variation_source(&self, v: VariationSource) {
        lock(&self.s).var_source = Some(v);
    }

    pub fn variation_source(&self) -> VariationSource {
        lock(&self.s).var_source.unwrap_or(VariationSource::Auto)
    }

    pub fn set_device_time(&self, t: DateTime<Utc>) {
        lock(&self.s).device_time = Some(t);
    }

    pub fn device_time(&self) -> Option<DateTime<Utc>> {
        lock(&self.s).device_time
    }
}

/// Why a navigation read gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavError {
    /// The read ran out of its time budget (it was too big).
    TooBig,
    /// The store failed; a text for the log, never for the plugin.
    Failed(String),
}

impl From<String> for NavError {
    fn from(s: String) -> Self {
        NavError::Failed(s)
    }
}

/// Time one navigation read may take.
pub const NAV_BUDGET: Duration = Duration::from_millis(500);

/// Reads of routes, marks, tracks and variation that never take the
/// engine's `core` lock. The engine supplies the real one; each method is a
/// bounded read that gives `TooBig` once it has used [`NAV_BUDGET`].
pub trait NavSource: Send + Sync {
    /// Marks in the box, nearest its centre first, at most `limit`.
    fn marks_in_box(
        &self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        limit: usize,
    ) -> Result<Vec<MarkData>, NavError>;
    fn mark(&self, id: uuid::Uuid) -> Result<Option<MarkData>, NavError>;
    /// At most `limit` route summaries.
    fn routes(&self, limit: usize) -> Result<Vec<RouteSummary>, NavError>;
    fn route(&self, id: uuid::Uuid) -> Result<Option<RouteData>, NavError>;
    /// One page of tracks, and how many there are. The track being
    /// recorded is left out (and not counted) when `hide_recording`.
    fn tracks(
        &self,
        offset: usize,
        limit: usize,
        hide_recording: bool,
    ) -> Result<(Vec<TrackInfo>, u32), NavError>;
    /// A track thinned to at most `max_points`, both ends kept. The track
    /// being recorded is "not found" when `hide_recording`.
    fn track(
        &self,
        id: uuid::Uuid,
        from_utc_ms: Option<i64>,
        to_utc_ms: Option<i64>,
        max_points: usize,
        hide_recording: bool,
    ) -> Result<Option<TrackData>, NavError>;
    /// Degrees, east positive.
    fn variation_deg_east(&self, at: LatLon) -> Result<f64, NavError>;
    fn active(&self) -> Option<Arc<ActiveInfo>>;
}

/// `TooBig` (over its time budget) is `TooLarge`: the read asked for too
/// much, and a smaller one will do. Not a fault of the plugin.
fn failed(what: &str, e: NavError) -> HostError {
    match e {
        NavError::TooBig => HostError::TooLarge,
        NavError::Failed(e) => {
            eprintln!("dhruva: plugin read of {what} failed: {e}");
            HostError::Failed(format!("{what} could not be read"))
        }
    }
}

fn parse_id(id: &str) -> Result<uuid::Uuid, HostError> {
    uuid::Uuid::parse_str(id).map_err(|_| HostError::InvalidInput("that is not an id".into()))
}

fn good_point(p: LatLon) -> bool {
    p.lat_deg.is_finite()
        && p.lon_deg.is_finite()
        && (-90.0..=90.0).contains(&p.lat_deg)
        && (-180.0..=180.0).contains(&p.lon_deg)
}

/// Keep at most `max` of `points`, always the first and the last, evenly
/// spread between.
pub fn thin<T: Clone>(points: &[T], max: usize) -> Vec<T> {
    let n = points.len();
    if max == 0 {
        return Vec::new();
    }
    if n <= max {
        return points.to_vec();
    }
    if max == 1 {
        return vec![points[0].clone()];
    }
    (0..max)
        .map(|i| points[i * (n - 1) / (max - 1)].clone())
        .collect()
}

/// A text kept short for a reply.
pub fn short(s: &str) -> String {
    s.chars().take(MAX_LABEL_CHARS).collect()
}

/// What the engine knows that the answer needs, taken once.
pub struct NavView {
    /// The follow status in the engine's published snapshot, and the id of
    /// the route it is for.
    pub follow: Option<FollowStatus>,
    pub active_id: Option<String>,
    /// The plugin may see the boat's live position (Position permission).
    /// Without it the follow status and the track being recorded are hidden.
    pub position: bool,
}

/// Answer one navigation read. The permission was checked by the caller.
pub fn serve_nav(
    request: &Request,
    nav: &dyn NavSource,
    view: &NavView,
) -> Result<Reply, HostError> {
    match request {
        Request::ReadMarksInBox {
            south_deg,
            west_deg,
            north_deg,
            east_deg,
            max,
        } => {
            let (s, w, n, e) = (*south_deg, *west_deg, *north_deg, *east_deg);
            if ![s, w, n, e].iter().all(|x| x.is_finite())
                || !(-90.0..=90.0).contains(&s)
                || !(-90.0..=90.0).contains(&n)
                || s > n
                || !(-180.0..=180.0).contains(&w)
                || !(-180.0..=180.0).contains(&e)
            {
                return Err(HostError::InvalidInput(
                    "that box is not on the earth".into(),
                ));
            }
            let limit = usize::from(*max).min(MAX_MARKS_IN_BOX);
            if limit == 0 {
                return Ok(Reply::Marks(Vec::new()));
            }
            let marks = nav
                .marks_in_box(s, w, n, e, limit)
                .map_err(|e| failed("marks", e))?;
            Ok(Reply::Marks(marks.into_iter().take(limit).collect()))
        }
        Request::ReadMark(id) => {
            let id = parse_id(id)?;
            Ok(Reply::Mark(nav.mark(id).map_err(|e| failed("a mark", e))?))
        }
        Request::ReadRoutes => {
            let mut v = nav.routes(MAX_LISTED).map_err(|e| failed("routes", e))?;
            v.truncate(MAX_LISTED);
            Ok(Reply::Routes(v))
        }
        Request::ReadRoute(id) => {
            let id = parse_id(id)?;
            Ok(Reply::Route(
                nav.route(id).map_err(|e| failed("a route", e))?,
            ))
        }
        Request::ReadTracks { page, page_size } => {
            let size = usize::from(*page_size).clamp(1, MAX_TRACKS_PAGE);
            let offset = usize::try_from(*page)
                .unwrap_or(usize::MAX)
                .saturating_mul(size);
            let (mut items, total) = nav
                .tracks(offset, size, !view.position)
                .map_err(|e| failed("tracks", e))?;
            items.truncate(MAX_TRACKS_PAGE);
            Ok(Reply::Tracks { items, total })
        }
        Request::ReadTrack {
            id,
            from_utc_ms,
            to_utc_ms,
            max_points,
        } => {
            let id = parse_id(id)?;
            if *max_points == 0 {
                return Err(HostError::InvalidInput("max_points is zero".into()));
            }
            let max = usize::try_from(*max_points)
                .unwrap_or(usize::MAX)
                .min(MAX_READ_POINTS);
            match nav
                .track(id, *from_utc_ms, *to_utc_ms, max, !view.position)
                .map_err(|e| failed("a track", e))?
            {
                Some(t) => Ok(Reply::Track(t)),
                None => Err(HostError::InvalidInput("there is no such track".into())),
            }
        }
        Request::ReadActive { max_points } => {
            let max = usize::try_from(*max_points)
                .unwrap_or(usize::MAX)
                .min(MAX_READ_POINTS);
            let Some(a) = nav.active() else {
                return Ok(Reply::Active {
                    route: None,
                    points: Vec::new(),
                    follow: None,
                });
            };
            // The live follow status shows where the boat is: it needs
            // Position as well as RoutesRead.
            let follow = view
                .follow
                .clone()
                .filter(|_| view.position && view.active_id.as_deref() == Some(a.id.as_str()));
            Ok(Reply::Active {
                route: Some(ActiveRoute {
                    id: a.id.clone(),
                    name: short(&a.name),
                    legs: a.legs,
                    length_nm: a.length_nm,
                }),
                points: thin(&a.points, max),
                follow,
            })
        }
        Request::ReadVariation(at) => {
            if !good_point(*at) {
                return Err(HostError::InvalidInput("that is not a position".into()));
            }
            let deg_east = nav
                .variation_deg_east(*at)
                .map_err(|e| failed("the variation", e))?;
            Ok(Reply::Variation { deg_east })
        }
        _ => Err(HostError::Failed("not a navigation read".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_log_text_cuts_on_a_char_boundary_and_strips() {
        let t = clean_log_text(&"\u{1F600}".repeat(900));
        assert!(t.len() <= LOG_LINE_BYTES);
        assert_eq!(t.len() % 4, 0);
        assert!(t.len() > 1000);
        assert_eq!(
            clean_log_text("a\nb\r\tc\u{202E}d\u{200B}e\u{0}f"),
            "a b  c d e f"
        );
        assert_eq!(clean_log_text("plain"), "plain");
    }

    #[test]
    fn the_log_gate_counts_per_second() {
        let mut g = LogGate::default();
        let t = Duration::from_millis(500);
        for _ in 0..100 {
            assert!(g.admit(t).write);
        }
        for _ in 0..7 {
            let a = g.admit(t);
            assert!(!a.write && a.summary.is_none());
        }
        let a = g.admit(t + Duration::from_secs(1));
        assert!(a.write);
        assert_eq!(a.summary, Some(7));
        // Nothing dropped: no summary.
        assert_eq!(g.admit(t + Duration::from_secs(1)).summary, None);
        // Flushed when nothing more is logged.
        let mut g = LogGate::default();
        for _ in 0..103 {
            g.admit(t);
        }
        assert_eq!(g.flush(t), None, "same second");
        assert_eq!(g.flush(t + Duration::from_secs(1)), Some(3));
        assert_eq!(g.flush(t + Duration::from_secs(2)), None);
    }

    /// A source that records what it was asked and answers with nothing.
    #[derive(Default)]
    struct Probe {
        asked: Mutex<Vec<String>>,
    }

    impl NavSource for Probe {
        fn marks_in_box(
            &self,
            _: f64,
            _: f64,
            _: f64,
            _: f64,
            limit: usize,
        ) -> Result<Vec<MarkData>, NavError> {
            lock(&self.asked).push(format!("marks {limit}"));
            Ok(Vec::new())
        }
        fn mark(&self, _: uuid::Uuid) -> Result<Option<MarkData>, NavError> {
            lock(&self.asked).push("mark".into());
            Ok(None)
        }
        fn routes(&self, limit: usize) -> Result<Vec<RouteSummary>, NavError> {
            lock(&self.asked).push(format!("routes {limit}"));
            Err(NavError::Failed("the store broke".into()))
        }
        fn route(&self, _: uuid::Uuid) -> Result<Option<RouteData>, NavError> {
            Ok(None)
        }
        fn tracks(
            &self,
            offset: usize,
            limit: usize,
            _: bool,
        ) -> Result<(Vec<TrackInfo>, u32), NavError> {
            lock(&self.asked).push(format!("tracks {offset} {limit}"));
            Ok((Vec::new(), 0))
        }
        fn track(
            &self,
            _: uuid::Uuid,
            _: Option<i64>,
            _: Option<i64>,
            max: usize,
            _: bool,
        ) -> Result<Option<TrackData>, NavError> {
            lock(&self.asked).push(format!("track {max}"));
            Ok(None)
        }
        fn variation_deg_east(&self, _: LatLon) -> Result<f64, NavError> {
            Ok(1.0)
        }
        fn active(&self) -> Option<Arc<ActiveInfo>> {
            None
        }
    }

    fn view() -> NavView {
        NavView {
            follow: None,
            active_id: None,
            position: true,
        }
    }

    fn marks_box(s: f64, w: f64, n: f64, e: f64, max: u16) -> Request {
        Request::ReadMarksInBox {
            south_deg: s,
            west_deg: w,
            north_deg: n,
            east_deg: e,
            max,
        }
    }

    #[test]
    fn nav_reads_check_and_clamp_their_input() {
        let p = Probe::default();
        let bad =
            |r: Request| matches!(serve_nav(&r, &p, &view()), Err(HostError::InvalidInput(_)));
        assert!(bad(marks_box(10.0, 0.0, 5.0, 1.0, 10)), "south above north");
        assert!(bad(marks_box(0.0, 0.0, 95.0, 1.0, 10)));
        assert!(bad(marks_box(0.0, -200.0, 5.0, 1.0, 10)));
        assert!(bad(marks_box(f64::NAN, 0.0, 5.0, 1.0, 10)));
        assert!(bad(Request::ReadMark("x".into())));
        assert!(bad(Request::ReadRoute("x".into())));
        assert!(bad(Request::ReadVariation(LatLon {
            lat_deg: 95.0,
            lon_deg: 0.0
        })));
        assert!(bad(Request::ReadTrack {
            id: uuid::Uuid::new_v4().to_string(),
            from_utc_ms: None,
            to_utc_ms: None,
            max_points: 0
        }));
        assert!(lock(&p.asked).is_empty(), "nothing bad reached the source");
        // A box that crosses 180 degrees is allowed; the count is clamped.
        assert_eq!(
            serve_nav(&marks_box(0.0, 170.0, 5.0, -170.0, u16::MAX), &p, &view()),
            Ok(Reply::Marks(Vec::new()))
        );
        assert_eq!(lock(&p.asked).pop().as_deref(), Some("marks 300"));
        // Zero marks asked for: the source is not asked.
        assert_eq!(
            serve_nav(&marks_box(0.0, 0.0, 5.0, 1.0, 0), &p, &view()),
            Ok(Reply::Marks(Vec::new()))
        );
        assert!(lock(&p.asked).is_empty());
        serve_nav(
            &Request::ReadTracks {
                page: 3,
                page_size: 0,
            },
            &p,
            &view(),
        )
        .unwrap();
        assert_eq!(lock(&p.asked).pop().as_deref(), Some("tracks 3 1"));
        serve_nav(
            &Request::ReadTrack {
                id: uuid::Uuid::new_v4().to_string(),
                from_utc_ms: None,
                to_utc_ms: None,
                max_points: u32::MAX,
            },
            &p,
            &view(),
        )
        .unwrap_err();
        assert_eq!(lock(&p.asked).pop().as_deref(), Some("track 10000"));
        // A store error is told to the plugin without its text.
        let Err(HostError::Failed(t)) = serve_nav(&Request::ReadRoutes, &p, &view()) else {
            panic!()
        };
        assert!(!t.contains("broke"), "{t}");
    }

    #[test]
    fn thin_keeps_both_ends() {
        let v: Vec<u32> = (0..100).collect();
        let t = thin(&v, 5);
        assert_eq!(t.len(), 5);
        assert_eq!((t[0], t[4]), (0, 99));
        assert_eq!(thin(&v, 1000).len(), 100);
        assert_eq!(thin(&v, 1), vec![0]);
        assert!(thin(&v, 0).is_empty());
    }

    #[test]
    fn a_file_removed_while_the_folder_is_scanned_is_not_a_failed_scan() {
        // A plugin writes and removes its files while the scan walks them:
        // an incomplete scan counts as over quota and stops it.
        let d = tempfile::tempdir().unwrap();
        for i in 0..2000 {
            std::fs::write(d.path().join(format!("f{i}")), b"").unwrap();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let churn = {
            let (stop, dir) = (stop.clone(), d.path().to_path_buf());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    for i in 0..2000 {
                        let p = dir.join(format!("f{i}"));
                        std::fs::remove_file(&p).unwrap();
                        std::fs::write(&p, b"").unwrap();
                    }
                }
            })
        };
        let failed = (0..200)
            .filter(|_| !scan_folder(d.path(), 100_000, 4).complete)
            .count();
        stop.store(true, Ordering::Relaxed);
        churn.join().unwrap();
        assert_eq!(failed, 0, "of 200 scans");
    }

    #[test]
    fn a_scan_stops_at_its_limits_and_counts_that_as_over() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..50 {
            std::fs::write(d.path().join(format!("f{i}")), [0u8; 10]).unwrap();
        }
        let s = scan_folder(d.path(), 1000, 8);
        assert_eq!(
            s,
            Scan {
                bytes: 500 + 50 * 4096,
                entries: 50,
                complete: true
            }
        );
        let s = scan_folder(d.path(), 10, 8);
        assert!(!s.complete);
        // Depth: a chain of folders.
        let mut p = d.path().to_path_buf();
        for i in 0..6 {
            p = p.join(format!("d{i}"));
        }
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("deep"), [0u8; 5]).unwrap();
        assert!(!scan_folder(d.path(), 1000, 3).complete);
        assert_eq!(scan_folder(d.path(), 1000, 16).bytes, 505 + 51 * 4096);
        // A link is not followed.
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("big"), vec![0u8; 100_000]).unwrap();
        std::os::unix::fs::symlink(other.path(), d.path().join("link")).unwrap();
        assert_eq!(scan_folder(d.path(), 1000, 16).bytes, 505 + 51 * 4096);
        // Missing folder: nothing, complete.
        assert_eq!(
            scan_folder(&d.path().join("none"), 10, 3),
            Scan {
                bytes: 0,
                entries: 0,
                complete: true
            }
        );
        let cell = QuotaCell::default();
        assert!(cell.begin() && !cell.begin());
        cell.finish(
            Scan {
                bytes: 5,
                entries: 0,
                complete: false,
            },
            1000,
        );
        assert!(cell.over());
        assert!(cell.begin());
        cell.finish(
            Scan {
                bytes: 5,
                entries: 0,
                complete: true,
            },
            1000,
        );
        assert!(!cell.over());
    }

    /// A plugin writes and removes files while its folder is measured. A
    /// file that goes between the listing and the look at it is not an
    /// unreadable one: that would stop the plugin as over its storage.
    #[test]
    fn a_file_removed_during_the_scan_does_not_spoil_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let d = tempfile::tempdir().unwrap();
        for i in 0..500 {
            std::fs::write(d.path().join(format!("f{i}")), b"x").unwrap();
        }
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    for i in 0..500 {
                        let f = d.path().join(format!("f{i}"));
                        std::fs::remove_file(&f).unwrap();
                        std::fs::write(&f, b"x").unwrap();
                    }
                }
            });
            let whole = (0..300).all(|_| scan_folder(d.path(), 10_000, 8).complete);
            stop.store(true, Ordering::Relaxed);
            assert!(whole, "a removed file counted as unreadable");
        });
    }
}
