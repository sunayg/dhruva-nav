<!-- SPDX-License-Identifier: Apache-2.0 OR MIT -->
# Sample and test plugins

Its own Cargo workspace (not part of the root one), licensed
`Apache-2.0 OR MIT`. The plugin API is the WIT package `dhruva:plugin@0.1.0`
in `crates/dhruva-plugin-api/wit`; the Rust guest SDK is
`crates/dhruva-plugin-sdk`.

Build everything (needs `rustup target add wasm32-wasip2`):

    scripts/build-plugins.sh

Each plugin comes out as a WebAssembly component in `target/plugins/<name>.wasm`.
Look at the API a component uses with `wasm-tools component wit <file>`.

## `range-rings`: the sample plugin

Draws rings of 1, 2, 3 ... nm around a saved mark. Its geometry is plain
Rust with a unit test that runs on the host:

    cargo test --manifest-path plugins/Cargo.toml -p range-rings --target x86_64-unknown-linux-gnu

## `place-button`: a button on a tapped place

"Show this place" is in the sheet of a tap on the chart; the press opens a
panel that says where. Used by the test kit's `place_button` test.

## `storage-probe`: the device-test plugin

`init` writes `probe/data.bin` (2.5 MiB, in three writes) with the SDK's
`StorageFile`, reads it back, and shows "storage ok" (or the error) as the
panel text. `scripts/pack-test-plugin.sh` packs it for
`app/integration_test/plugins_test.dart`. Its id is `org.example.storage-probe`
(`org.dhruva.*` and `org.dhruvanav.*` are reserved and refused unsigned).

## `field-probe`: the `fields` plugin

Drives the `fields` interface through the whole chain (guest, host, engine,
field store). One job, `script`, whose name picks the scenario: `big`
publishes a wind field of 4.7 MB (more than two messages' worth), lists,
samples and reads it back and says whether every value is equal; `bad`
publishes five fields that each break a rule; `small:<dataset>`, `list`,
`sample:<id>`, `read:<id>` and `remove:<id>` do one call each. Each step is
one log line, `script <name> <step> <result>`. Used by the engine's
`plugin_fields` tests.

## `forecast-probe`: forecasts between plugins

Both sides of `forecasts`: installed twice, one asks (panel buttons `ask`,
`get-0` to `get-2`, `cancel`) and the other offers a job that works, one that
fails and one that runs until it is cancelled. Each step is a log line
starting `forecast`. Used by the engine's `plugin_forecasts` tests and the
test kit's `forecasts` tests.

## `bad/*`: plugins that misbehave on purpose

For the host's tests. Each does one thing, and nothing else.

| Plugin | What it does | Where |
|---|---|---|
| `spin-quick` | loops forever | `on-event` |
| `forecast-no-export` | wants `forecast-asked` without the `forecast-guest` export; the host refuses it at load (with the setting `no-wants` it loads, and its command `ask` is refused) | load |
| `big-offers` | offers 256 commands with 20,000-character titles | `init` |
| `spin-job` | loops forever, ignores the cancel flag | `run-job` (job `spin`) |
| `memory-hog` | grows memory 1 MiB at a time, to 2 GiB | `init` |
| `stack-overflow` | recurses without end | `run-command("go")` |
| `trap-init` | executes `unreachable` | `init` |
| `huge-layer` | publishes a layer of 300,000 features | `run-command("go")` |
| `notice-flood` | raises 1,000 notices | `init` |
| `deep-panel` | sets a panel 10,000 levels deep | `run-command("go")` |
| `sleep-quick` | sleeps 60 s (a WASI poll, in host code) | `on-event` |
| `tcp-connect` | tries a TCP connection; the host must refuse | `run-command("go")` |
| `fs-open` | opens the file named by `path` with `std::fs`: the host has no folder, so it always fails | `run-command("go")` |
| `storage-ops` | drives `storage` and `files`: write, read, set-size, size, list, remove, rename, fill, fill-files, read-all, pick, pick-read, pick-drop, picks | `run-command("go")`; jobs `script` (the fixed scripts, job `read-big` for the perf test) |
| `host-block` | makes one host call (a log line) in `go` and in the job `work`; the tests block that call | `run-command("go")`, job `work` |
| `old-shape` | exports `guest` with other types under the same API version; the host says to rebuild it | load |
| `old-interface` | built for a made-up `dhruva:plugin@0.0.9`; the host refuses it at load with "Rebuild this plugin for this Dhruva" | load |
| `drafts-later-stub` | proposes a stage 6 draft (`drafts-later`, still reserved and `@unstable`); only has to build, the host refuses it at load | load |

## `kit-probe`: for the test kit

Not a sample and not bad: a plugin whose commands call the host API and
answer with a short text (`check`, `mask`, `depth`, `fields`, `fetch`,
`show`, `messy`). `crates/dhruva-plugin-testkit` tests use it. It uses
`fields` and `chart-query`, which the kit answers with fakes.
