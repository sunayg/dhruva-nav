// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine as the app and a release build see it: no `test-hooks`
//! feature. Each `compile_fail` example names the error code it must fail
//! with, so a typo cannot make it pass. If a hook is back, the example
//! compiles and the test fails.
//!
//! What stays (they cannot change trust or the network):
//!
//! ```
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks::default();
//! ```
//!
//! The project-keys hook is gone:
//!
//! ```compile_fail,E0560
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { project_keys: None, ..Default::default() };
//! ```
//!
//! So is the network hook field:
//!
//! ```compile_fail,E0560
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { net: None, ..Default::default() };
//! ```
//!
//! And its type:
//!
//! ```compile_fail,E0432
//! use dhruva_engine::plugins::net::NetTest;
//! ```
//!
//! A project key cannot be added by hand:
//!
//! ```compile_fail,E0599
//! use dhruva_engine::plugins::package::ProjectKeys;
//! let _ = ProjectKeys::none().with_key([0; 32], false);
//! ```
