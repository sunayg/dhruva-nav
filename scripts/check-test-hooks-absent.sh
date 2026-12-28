#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks that a release build has none of the engine's test hooks (the
# `test-hooks` feature: PluginHooks::project_keys, PluginHooks::net,
# PluginHooks::storage_hook (and StorageHook), Engine::plugin_picked_open,
# plugin_file_pool_idle, plugin_file_counts, plugin_quota_stored and
# chart_query_for_tests,
# plugin_test_set_chart_time_without_command and plugin_test_wake_chart_time,
# field_cache_stats, plugin_test_field_cache_cap and plugin_layer_cache_entries,
# FetchPool::idle, NetTest, PluginHooks::copy_hook and workers,
# ProjectKeys::with_key, Folder::fail_next_write_full and _after, QuotaCell::set_mid_scan_hook) and no in-process plugin host.
#  1. No normal dependency path of the app's Rust crate (dhruva_bridge) or of
#     Dhruva's MCP server (dhruvad) turns `test-hooks` or `in-process-host` on
#     for dhruva-engine (`cargo tree`, dev-dependencies left out).
#  2. The engine builds in release without the feature, and
#     crates/dhruva-engine/hooks-check (outside the root workspace, so the
#     engine's own test features do not reach it) holds `compile_fail`
#     examples: each hook, used the way a test uses it, must not compile.
# Needs: cargo.
set -euo pipefail
cd "$(dirname "$0")/.."

# 1. Features of dhruva-engine in each program's graph (normal edges only).
for package in dhruva_bridge dhruvad; do
  tree=$(cargo tree -p "$package" -e normal,features -i dhruva-engine --prefix none)
  echo "$tree"
  if grep -E 'dhruva-engine feature "(test-hooks|in-process-host)"' <<<"$tree"; then
    echo "error: the graph of $package turns on a test-only feature of dhruva-engine" >&2
    exit 1
  fi
done

# 2. The release build, and the hooks are not there.
cargo build --release -p dhruva-engine
cargo test --locked --manifest-path crates/dhruva-engine/hooks-check/Cargo.toml --doc
echo "ok: no test hooks in the release configuration"
