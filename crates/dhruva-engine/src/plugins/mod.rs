// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine side of the plugin system.

mod store;

pub use store::{HostKind, InstallSource, InstalledPlugin, LayerPref, PluginStore};
