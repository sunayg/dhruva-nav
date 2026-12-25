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
    /// Part of the chart's data is damaged (the inner error); the rest was
    /// drawn. Drawing again gives the same result.
    #[error("chart partly damaged: {0}")]
    PartlyDamaged(Box<ChartError>),
    /// An update file of another edition beside an ENC cell, skipped. The
    /// cell is not affected.
    #[error("update file ignored: {0}")]
    UpdateIgnored(String),
    /// The producer has cancelled the ENC cell (an update with edition 0).
    #[error("chart cancelled: {0}")]
    Cancelled(String),
    /// The reader crashed (a bug in Dhruva); the chart is left out.
    #[error("chart reader failed: {0}")]
    Panicked(String),
    /// An error of a file in a folder that has not changed since the chart
    /// list was saved, as the scan that saved it reported it (issue #107).
    #[error("{0}")]
    Saved(String),
}

impl ChartError {
    /// The same file gives the same error until it changes: the file is
    /// damaged or not of a kind Dhruva reads. Not so an I/O error (a read
    /// that failed, no permission, too many open files, a locked
    /// database) or a reader crash: those may pass (issue #107).
    pub fn is_lasting(&self) -> bool {
        match self {
            ChartError::Corrupt(_)
            | ChartError::UnsupportedProjection(_)
            | ChartError::Unsupported(_)
            | ChartError::UpdateIgnored(_)
            | ChartError::Cancelled(_)
            // Kept by a scan only when it was lasting.
            | ChartError::Saved(_) => true,
            ChartError::PartlyDamaged(e) => e.is_lasting(),
            ChartError::Io(_) | ChartError::Panicked(_) => false,
        }
    }
}

/// Run `f`, turning a panic into [`ChartError::Panicked`] so one bad chart
/// cannot take down a scan, a tile or the process.
pub(crate) fn catch_panic<T>(f: impl FnOnce() -> Result<T, ChartError>) -> Result<T, ChartError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".into());
            Err(ChartError::Panicked(msg))
        }
    }
}
