// SPDX-License-Identifier: GPL-3.0-or-later

/// Why a CM93 cell could not be read.
#[derive(Debug, thiserror::Error)]
pub enum Cm93Error {
    #[error("cannot read CM93 file: {0}")]
    Io(#[from] std::io::Error),
    #[error("corrupt CM93 cell: {0}")]
    Corrupt(String),
    #[error("CM93 cell is too big ({0} bytes)")]
    TooBig(u64),
}
