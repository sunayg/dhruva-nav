// SPDX-License-Identifier: GPL-3.0-or-later

//! What an AI app can reach in Dhruva, behind the gate.

#[cfg(feature = "reader")]
pub mod desk;
#[cfg(feature = "gate")]
pub mod drafts_box;
#[cfg(feature = "engine")]
pub mod engine_side;
#[cfg(feature = "gate")]
pub mod gate;
#[cfg(feature = "gate")]
pub mod live;
#[cfg(feature = "gate")]
pub mod look_ups;
#[cfg(feature = "gate")]
pub mod pairing;
#[cfg(feature = "reader")]
pub mod reader;
#[cfg(feature = "reader")]
pub mod saved;
#[cfg(feature = "gate")]
mod socket;
/// The tools themselves. Only the desk calls these: they do not look at the
/// gate.
#[cfg(feature = "reader")]
pub mod tools;
#[cfg(feature = "gate")]
pub mod vpn;
