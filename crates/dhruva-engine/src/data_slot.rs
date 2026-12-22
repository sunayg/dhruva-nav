// SPDX-License-Identifier: GPL-3.0-or-later

//! The main data file (`dhruva.sqlite`) as the engine holds it: open, or
//! unavailable with a reason. Lives in `Inner.data`, outside `core`, so the
//! anchor watch, fixes and alarms never wait on it.

use crate::error::EngineError;
use crate::store::Store;

/// Why the main data file cannot be used, in words for the user.
#[derive(Debug, Clone, PartialEq)]
pub struct DataStoreError {
    /// Shown as it is.
    pub message: String,
    /// Whether the user may start a new, empty data file.
    pub can_start_new: bool,
}

/// The main store, or the reason there is none.
// `Unavailable` is first produced when the engine opens with a broken main
// file (a later task).
#[allow(dead_code)]
pub(crate) enum DataSlot {
    Open(Store),
    Unavailable(DataStoreError),
}

impl DataSlot {
    /// The open store, or `DataUnavailable` with the stored message.
    pub(crate) fn store(&mut self) -> Result<&mut Store, EngineError> {
        match self {
            DataSlot::Open(s) => Ok(s),
            DataSlot::Unavailable(e) => Err(EngineError::DataUnavailable(e.message.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_slot_gives_its_message() {
        let mut slot = DataSlot::Unavailable(DataStoreError {
            message: "Marks, routes and tracks could not be opened: x.".into(),
            can_start_new: true,
        });
        match slot.store() {
            Err(EngineError::DataUnavailable(m)) => {
                assert_eq!(m, "Marks, routes and tracks could not be opened: x.");
            }
            _ => panic!("expected DataUnavailable"),
        }
    }
}
