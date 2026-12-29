// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `jobs`, and a fetch that answers presses while it waits.

pub use crate::dhruva::plugin::jobs::*;

use crate::dhruva::plugin::net;
use crate::dhruva::plugin::types::{FetchRequest, FetchResponse, HostError, PanelPress, Wake};

/// `net::fetch` for a job: presses that come while the server is slow go to
/// `on_press` (handle them as `on_ui` would). A cancelled job gives
/// `HostError::Failed("cancelled")`.
///
/// It takes every answer `jobs::wait` gives, so have no other fetch of your
/// own started while it runs.
pub fn fetch(
    job: u64,
    req: &FetchRequest,
    mut on_press: impl FnMut(PanelPress),
) -> Result<FetchResponse, HostError> {
    let mine = net::start_fetch(req)?;
    loop {
        match wait(job, 1000)? {
            Wake::Nothing => {}
            Wake::Cancelled => return Err(HostError::Failed("cancelled".into())),
            Wake::Press(p) => on_press(p),
            Wake::Fetched((n, result)) if n == mine => return result,
            Wake::Fetched(_) => {}
        }
    }
}
