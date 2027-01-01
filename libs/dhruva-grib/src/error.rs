// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

/// A problem with one message of a GRIB file.
///
/// `index` counts from 0 in file order; the text shows it from 1, as a person
/// counts: "message 7: uses PNG packing, not supported".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsgError {
    pub index: usize,
    pub reason: String,
}

impl MsgError {
    pub fn new(index: usize, reason: impl Into<String>) -> Self {
        Self {
            index,
            reason: reason.into(),
        }
    }
}

impl fmt::Display for MsgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "message {}: {}", self.index + 1, self.reason)
    }
}

impl std::error::Error for MsgError {}
