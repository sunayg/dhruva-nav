// SPDX-License-Identifier: GPL-3.0-or-later

/// Errors from reading a chart file.
#[derive(Debug, thiserror::Error)]
pub enum ChartError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The file is damaged or not a chart of the expected format.
    #[error("corrupt chart: {0}")]
    Corrupt(String),
    /// The chart uses a projection that cannot be georeferenced.
    #[error("unsupported projection: {0}")]
    UnsupportedProjection(String),
    /// Valid but not handled (for example a wrong canvas size).
    #[error("unsupported: {0}")]
    Unsupported(String),
}
