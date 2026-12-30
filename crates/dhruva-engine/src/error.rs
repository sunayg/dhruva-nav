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
    /// A download would replace the charts in this folder (the other form
    /// of the region, made by a download) and the user has not said yes
    /// to "Replace?" (#99). The text is the folder name.
    #[error("{0}")]
    ReplaceNeeded(String),
    /// A chart download could not reach the internet.
    #[error("No internet connection.")]
    NoInternet,
    /// A chart server took the connection, then stopped answering until a
    /// time limit ran out (#100). The internet may be fine.
    #[error("The server stopped responding. Try again.")]
    NoAnswer,
    /// A chart server was not reached: a reason other than the two above,
    /// or no secure connection. The text is the technical reason.
    #[error("{0}")]
    Unreachable(String),
    /// A chart server answered with an error or not as asked. The text is
    /// meant to be shown to the user as it is.
    #[error("{0}")]
    Server(String),
    /// A chart download does not fit in the free space of the Charts
    /// folder's volume.
    #[error("Not enough free space: {need_bytes} bytes needed, {free_bytes} free.")]
    NoRoom { need_bytes: u64, free_bytes: u64 },
    /// A downloaded archive is unsafe or cannot be unpacked; the text names
    /// the pack and the file.
    #[error("{0}")]
    BadArchive(String),
    /// A download cannot do this now (the pack is already in Downloads,
    /// or it is being moved into place). The text says why.
    #[error("{0}")]
    Busy(String),
    /// An update of an installed pack was asked for on a metered network
    /// (mobile data). Updates wait for Wi-Fi.
    #[error("Updates download on Wi-Fi only.")]
    MeteredUpdate,
}

impl From<rusqlite::Error> for EngineError {
    fn from(e: rusqlite::Error) -> Self {
        EngineError::Store(e.to_string())
    }
}
