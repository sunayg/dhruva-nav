// SPDX-License-Identifier: GPL-3.0-or-later

/// Errors from reading an S-57 / ISO 8211 file.
#[derive(Debug, thiserror::Error)]
pub enum S57Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The file is damaged or not an ISO 8211 / S-57 file.
    #[error("corrupt S-57 file: {0}")]
    Corrupt(String),
    /// Valid but not handled by this reader.
    #[error("unsupported: {0}")]
    Unsupported(String),
}
