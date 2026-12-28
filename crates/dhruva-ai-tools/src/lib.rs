// SPDX-License-Identifier: GPL-3.0-or-later

//! What an AI app can reach in Dhruva, behind the gate.

#[cfg(feature = "reader")]
pub mod desk;
#[cfg(feature = "gate")]
pub mod gate;
#[cfg(feature = "gate")]
pub mod look_ups;
#[cfg(feature = "gate")]
pub mod pairing;
#[cfg(feature = "reader")]
pub mod reader;
#[cfg(feature = "reader")]
pub mod saved;
#[cfg(feature = "reader")]
pub mod tools;
