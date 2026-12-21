// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;
use std::path::PathBuf;

/// Where in a file a problem was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    File,
    Header,
    Record(usize),
    Line(usize),
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::File => Ok(()),
            Place::Header => write!(f, ", header"),
            Place::Record(n) => write!(f, ", record {n}"),
            Place::Line(n) => write!(f, ", line {n}"),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TideError {
    #[error("{}: {source}", file.display())]
    Io {
        file: PathBuf,
        source: std::io::Error,
    },
    #[error("{}{place}: {msg}", file.display())]
    Format {
        file: PathBuf,
        place: Place,
        msg: String,
    },
    #[error("No prediction for {year} in this data")]
    YearOutOfRange { year: i32 },
    #[error("No reference station for {station}")]
    MissingReference { station: String },
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Invalid input: {0}")]
    InvalidInput(String),
}

impl TideError {
    pub(crate) fn format(file: &std::path::Path, place: Place, msg: impl Into<String>) -> Self {
        TideError::Format {
            file: file.to_path_buf(),
            place,
            msg: msg.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_file_and_place() {
        let e = TideError::format(
            std::path::Path::new("bad.tcd"),
            Place::Record(12),
            "string runs past the end",
        );
        assert_eq!(
            e.to_string(),
            "bad.tcd, record 12: string runs past the end"
        );
        let e = TideError::format(std::path::Path::new("x.idx"), Place::Line(3), "bad");
        assert_eq!(e.to_string(), "x.idx, line 3: bad");
    }
}
