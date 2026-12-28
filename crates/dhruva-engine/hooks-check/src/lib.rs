// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine as the app and a release build see it: no `test-hooks`
//! feature (`scripts/check-test-hooks-absent.sh`).
//!
//! Stable rustdoc does **not** check the error code of a `compile_fail`
//! example, so a `compile_fail` alone proves little: it also "passes" when a
//! path was merely renamed. What guarantees the check is each `compile_fail`
//! paired with a positive example that must compile and that names the same
//! path, minus the hook. If the hook comes back, the positive exhaustive
//! literal stops compiling, or the `compile_fail` twin starts compiling.
//! If the path is renamed, the positive control stops compiling.
//!
//! What stays, with no field left over (no `..`: any returned hook field
//! breaks it):
//!
//! ```
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { time: None };
//! ```
//!
//! No project-keys hook field, no code hook field, no network hook field:
//!
//! ```compile_fail
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { project_keys: None, ..Default::default() };
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { code: None, ..Default::default() };
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { net: None, ..Default::default() };
//! ```
//!
//! No file-worker hook field, and no type for it (the positive twin names the
//! plugin hooks the same way and leaves the field out):
//!
//! ```compile_fail
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { storage_hook: None, ..Default::default() };
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::StorageHook;
//! ```
//!
//! ```
//! use dhruva_engine::plugins::PluginHooks;
//! let _ = PluginHooks { ..Default::default() };
//! ```
//!
//! The engine's test-only readings of the file workers and the quota count are
//! not there either (the positive twin names the always-there
//! `plugin_states`):
//!
//! ```
//! use dhruva_engine::Engine;
//! fn _there(e: &Engine) { let _ = e.plugin_states(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.plugin_picked_open("a"); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.plugin_file_pool_idle(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.plugin_test_set_chart_time_without_command(None); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { e.plugin_test_wake_chart_time(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.field_cache_stats(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { e.plugin_test_field_cache_cap(1); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.plugin_layer_cache_entries(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.plugin_file_counts("a"); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.plugin_quota_stored("a"); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::Engine;
//! fn _gone(e: &Engine) { let _ = e.chart_query_for_tests(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::net::FetchPool;
//! fn _gone(p: &FetchPool) { let _ = p.idle(); }
//! ```
//!
//! ```
//! use dhruva_engine::plugins::net::FetchPool;
//! fn _there(p: &FetchPool) { let _ = p.counts("a"); }
//! ```
//!
//! The network module is there (positive control), and its test type is not:
//!
//! ```
//! use dhruva_engine::plugins::net::address_allowed;
//! let _ = address_allowed;
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::net::NetTest;
//! ```
//!
//! The hooks of a copy of the plugins and of the worker count:
//!
//! ```compile_fail
//! let mut h = dhruva_engine::plugins::PluginHooks::default();
//! h.copy_hook = None;
//! ```
//!
//! ```compile_fail
//! let mut h = dhruva_engine::plugins::PluginHooks::default();
//! h.copy_within = None;
//! ```
//!
//! ```compile_fail
//! let mut h = dhruva_engine::plugins::PluginHooks::default();
//! h.workers = None;
//! ```
//!
//! `ProjectKeys` is there and can be made empty (positive control); a key
//! cannot be added by hand:
//!
//! ```
//! use dhruva_engine::plugins::package::ProjectKeys;
//! let _ = ProjectKeys::none();
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::package::ProjectKeys;
//! let _ = ProjectKeys::none().with_key([0; 32], false);
//! ```
//!
//! The storage service is there (positive control, with the method that is
//! always there); its full-disk hook is not:
//!
//! ```
//! use dhruva_engine::plugins::storage::Folder;
//! fn _there(f: &Folder) { let _ = f.size("a"); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::storage::Folder;
//! fn _gone(f: &Folder) { f.fail_next_write_full(); }
//! ```
//!
//! Same for the partial-write hook:
//!
//! ```
//! use dhruva_engine::plugins::storage::Folder;
//! fn _there(f: &Folder) { let _ = f.list(); }
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::storage::Folder;
//! fn _gone(f: &Folder) { f.fail_next_write_full_after(10); }
//! ```
//!
//! The quota cell is there (positive control); its mid-scan hook is not:
//!
//! ```
//! use dhruva_engine::plugins::services::QuotaCell;
//! let _ = QuotaCell::default().stored();
//! ```
//!
//! ```compile_fail
//! use dhruva_engine::plugins::services::QuotaCell;
//! QuotaCell::default().set_mid_scan_hook(std::sync::Arc::new(|| {}));
//! ```
