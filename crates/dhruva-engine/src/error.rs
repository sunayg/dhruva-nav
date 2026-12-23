// SPDX-License-Identifier: GPL-3.0-or-later

/// Errors from the engine.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The database failed or holds unreadable data.
    #[error("store error: {0}")]
    Store(String),
    /// A chart could not be read.
    #[error("chart error: {0}")]
    Chart(String),
    /// The requested route, track or other item does not exist.
    #[error("not found")]
    NotFound,
    /// The device that sent the fix is not marked "Boat GPS".
    #[error("fix is not from the Boat GPS")]
    NotBoatGps,
    /// An argument is out of range or not a finite number.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// A file cannot be used; the message names it.
    #[error("bad file: {0}")]
    BadFile(String),
    /// No position fix is available.
    #[error("no position fix")]
    NoFix,
    /// A tide or current request failed. The text is meant to be shown to
    /// the user as it is.
    #[error("{0}")]
    Tide(String),
    /// The main data file (marks, routes, tracks, settings) cannot be used
    /// now. The text is meant to be shown to the user as it is.
    #[error("{0}")]
    DataUnavailable(String),
    /// A chart import step failed; the text names the file or folder.
    #[error("{0}")]
    Import(#[from] crate::import::ImportError),
    /// An import is open already (one at a time).
    #[error("An import is already running")]
    ImportBusy,
}

impl From<rusqlite::Error> for EngineError {
    fn from(e: rusqlite::Error) -> Self {
        EngineError::Store(e.to_string())
    }
}
