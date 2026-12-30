// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of chart sources: bundled with the app, replaceable by a newer
//! copy that a person fetched with "Refresh list". A broken or older copy
//! never replaces a good one.

use dhruva_core::names::{part_ok, rel_ok};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

pub const SCHEMA: u32 = 1;
pub const SAVED_NAME: &str = "chart-sources.json";
/// Where "Refresh list" fetches the newest list: the same file on the
/// repo's main branch.
pub const REMOTE_URL: &str =
    "https://raw.githubusercontent.com/sunayg/dhruva-nav/main/data/chart-sources.json";
const BUNDLED: &str = include_str!("../../../data/chart-sources.json");

#[derive(Debug, thiserror::Error)]
pub enum ListError {
    #[error("invalid source list: {0}")]
    Invalid(String),
    #[error("could not save the source list: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Kap,
    Mbtiles,
    S57,
    Shapefile,
    Pmtiles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveKind {
    #[serde(rename = "7z")]
    SevenZ,
    #[serde(rename = "zip")]
    Zip,
    #[serde(rename = "none")]
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pack {
    pub id: String,
    pub name: String,
    /// The name to show instead of `name`. The folder on disk is made
    /// from `name`, which therefore never changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub url: String,
    pub bytes: u64,
    pub unpacked_bytes: u64,
    #[serde(default)]
    pub edition: Option<String>,
    /// `[west, south, east, north]`; `west > east` means it crosses 180°.
    #[serde(default)]
    pub bbox_deg: Option<[f64; 4]>,
    /// The box was drawn by hand, not read from the chart files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bbox_approx: bool,
    /// Groups the KAP and MBTiles packs of one region.
    #[serde(default)]
    pub region: Option<String>,
    /// What kind of pack this is, for the list ("state pack").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

impl Pack {
    /// The name to show: the title or, without one, the name.
    pub fn shown_name(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(&self.name)
    }
}

fn default_ratio() -> u32 {
    10
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub home: String,
    pub format: Format,
    pub archive: ArchiveKind,
    #[serde(default)]
    pub official: bool,
    #[serde(default)]
    pub planning_only: bool,
    pub licence: String,
    pub licence_url: String,
    #[serde(default)]
    pub attribution: Option<String>,
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default)]
    pub keep: Vec<String>,
    #[serde(default = "default_ratio")]
    pub max_ratio: u32,
    #[serde(default)]
    pub needs_reader: bool,
    /// Kept file path stem -> new stem (extension kept).
    #[serde(default)]
    pub rename: Vec<(String, String)>,
    #[serde(default)]
    pub packs: Vec<Pack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceList {
    pub schema: u32,
    pub list_version: u32,
    /// The day the list was made (`YYYY-MM-DD`), shown with the saved list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    pub sources: Vec<Source>,
}

fn bad<T>(msg: String) -> Result<T, ListError> {
    Err(ListError::Invalid(msg))
}

fn https(field: &str, id: &str, url: &str) -> Result<(), ListError> {
    if url.starts_with("https://") && url.len() > 8 {
        Ok(())
    } else {
        bad(format!("{field} of {id} must start with https://"))
    }
}

fn check_bbox(id: &str, b: &[f64; 4]) -> Result<(), ListError> {
    let [w, s, e, n] = *b;
    let lon = |x: f64| (-180.0..=180.0).contains(&x);
    if !(lon(w) && lon(e) && (-90.0..=90.0).contains(&s) && (-90.0..=90.0).contains(&n) && s <= n) {
        return bad(format!("bbox_deg of {id} is out of range"));
    }
    Ok(())
}

fn validate(l: &SourceList) -> Result<(), ListError> {
    if l.schema != SCHEMA {
        return bad(format!("schema {} is not supported", l.schema));
    }
    let mut ids = HashSet::new();
    for s in &l.sources {
        if !part_ok(&s.id) {
            return bad(format!("id {:?}", s.id));
        }
        if !ids.insert(s.id.clone()) {
            return bad(format!("duplicate id {:?}", s.id));
        }
        https("home url", &s.id, &s.home)?;
        https("licence_url", &s.id, &s.licence_url)?;
        if !(1..=100).contains(&s.max_ratio) {
            return bad(format!("max_ratio of {} must be 1 to 100", s.id));
        }
        for (from, to) in &s.rename {
            if !rel_ok(from) || !part_ok(to) {
                return bad(format!("rename of {} has an unsafe name", s.id));
            }
        }
        for p in &s.packs {
            if !part_ok(&p.id) {
                return bad(format!("id {:?}", p.id));
            }
            if !ids.insert(p.id.clone()) {
                return bad(format!("duplicate id {:?}", p.id));
            }
            https("url", &p.id, &p.url)?;
            if let Some(b) = &p.bbox_deg {
                check_bbox(&p.id, b)?;
            }
        }
    }
    Ok(())
}

/// Parse and check a source list.
pub fn parse(json: &str) -> Result<SourceList, ListError> {
    let l: SourceList =
        serde_json::from_str(json).map_err(|e| ListError::Invalid(e.to_string()))?;
    validate(&l)?;
    Ok(l)
}

/// The list that ships with the app.
pub fn bundled() -> SourceList {
    parse(BUNDLED).expect("bundled chart-sources.json is valid")
}

/// A saved newer copy if it is valid and newer than the bundled one, else
/// the bundled list.
pub fn load(data_dir: &Path) -> SourceList {
    let b = bundled();
    match std::fs::read_to_string(data_dir.join(SAVED_NAME))
        .ok()
        .and_then(|t| parse(&t).ok())
    {
        Some(s) if s.list_version > b.list_version => s,
        _ => b,
    }
}

/// Save `json` if it is valid and newer than the list now in use. `Ok(false)`
/// means it was valid but not newer; `Err` means it was broken. Nothing is
/// written unless the answer is `Ok(true)`.
pub fn accept_newer(data_dir: &Path, json: &str) -> Result<bool, ListError> {
    let new = parse(json)?;
    if new.list_version <= load(data_dir).list_version {
        return Ok(false);
    }
    std::fs::create_dir_all(data_dir)?;
    let tmp = data_dir.join(format!("{SAVED_NAME}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, data_dir.join(SAVED_NAME))?;
    Ok(true)
}
