// SPDX-License-Identifier: GPL-3.0-or-later

//! Dhruva's data file, read-only. Saved routes, marks, tracks and the chart
//! settings come from here. Dhruva may be running and writing to it.
//!
//! The safety file (anchor watch, man overboard, route following) is never
//! opened.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use dhruva_engine::engine::{
    DB_FILE, KEY_CHART_DIRS, KEY_CHARTS_OFF, KEY_CM93_OFFSETS, KEY_DETAIL, KEY_FOLDER_NAMES,
    KEY_FOLDER_ORDER, KEY_GROUP_ACTIVE, KEY_GROUPS_AUTO, KEY_HIDDEN, KEY_LIBRARY_KNOWN, KEY_S52,
};
use dhruva_engine::tides::{KEY_BUILTIN_OFF, KEY_FILES};
use dhruva_engine::{ChartGroup, EngineError, Store};

type Result<T> = std::result::Result<T, EngineError>;

/// The only settings the server takes from Dhruva, besides the CM93 offsets
/// (every key starting [`KEY_CM93_OFFSETS`]). Nothing else may be copied,
/// above all nothing of the anchor watch or route following.
pub(crate) const COPIED_KEYS: [&str; 12] = [
    KEY_CHART_DIRS,
    KEY_LIBRARY_KNOWN,
    KEY_GROUP_ACTIVE,
    KEY_GROUPS_AUTO,
    KEY_DETAIL,
    KEY_HIDDEN,
    KEY_CHARTS_OFF,
    KEY_FOLDER_NAMES,
    KEY_FOLDER_ORDER,
    KEY_S52,
    KEY_FILES,
    KEY_BUILTIN_OFF,
];

/// Dhruva's data file.
#[derive(Debug, Clone)]
pub struct Saved {
    path: PathBuf,
}

/// What of Dhruva's settings decides which charts and tides are read.
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderSettings {
    /// Setting keys and values, as Dhruva saved them.
    pub rows: Vec<(String, String)>,
    pub groups: Vec<ChartGroup>,
    /// Differs when `rows` or `groups` differ.
    pub fingerprint: u64,
}

impl Saved {
    /// The data file in Dhruva's data folder `dhruva_data`.
    pub fn at(dhruva_data: &Path) -> Saved {
        Saved {
            path: dhruva_data.join(DB_FILE),
        }
    }

    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// Open the file, run `f` on it and close it. `f` sees one state of the
    /// file. It should be short: the file is not kept open between calls, so
    /// that Dhruva can tidy it.
    pub fn read<T>(&self, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
        f(&Store::open_read_only(&self.path)?)
    }

    pub fn reader_settings(&self) -> Result<ReaderSettings> {
        let (rows, groups) = self.read(|store| {
            let mut rows = Vec::new();
            for key in COPIED_KEYS {
                if let Some(value) = store.get_setting(key)? {
                    rows.push((key.to_string(), value));
                }
            }
            rows.extend(store.settings_with_prefix(KEY_CM93_OFFSETS)?);
            Ok((rows, store.list_chart_groups()?))
        })?;
        let fingerprint = fingerprint(&rows, &groups);
        Ok(ReaderSettings {
            rows,
            groups,
            fingerprint,
        })
    }
}

fn fingerprint(rows: &[(String, String)], groups: &[ChartGroup]) -> u64 {
    let mut h = DefaultHasher::new();
    rows.hash(&mut h);
    groups.len().hash(&mut h);
    for g in groups {
        (&g.id, &g.name, g.elements.len()).hash(&mut h);
        for e in &g.elements {
            (&e.path, &e.excluded).hash(&mut h);
        }
    }
    h.finish()
}
