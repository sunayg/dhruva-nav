<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# AI part 3: Dhruva's MCP server over a VPN. Implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Status: needs part 1 merged,** not part 2. Code facts are from `10717b8`, before
`crates/dhruvad` was written: check its names first.

**Goal:** an AI app on the person's phone can use Dhruva's MCP server over their
own VPN, after the same yes in Dhruva, and nobody on another network can reach it.

**Architecture:** Dhruva's switch starts `dhruvad serve`, a separate process that
goes on when Dhruva closes. It finds the VPN's address and listens only there, tied
to the VPN's network device. A small guard checks each call before `rmcp` sees it.
Tools go through part 1's desk, which reads the same list of let-in apps.

**Tech stack:** part 1's, plus in `dhruvad` only: `rmcp` feature
`transport-streamable-http-server`, `hyper` 1 (`server`, `http1`), `hyper-util`
(`tokio`), `http-body-util`, `socket2`, `netlink-packet-route`, `netlink-sys`.

**Spec:** `docs/superpowers/specs/2026-12-28-ai-stage-design.md`, §4 "The same gate
over a VPN", §7, §9 part 3, §12. Read it first.

## Global constraints

- Never on a Wi-Fi, wired, mobile, loopback or public address. When it can't be
  sure, it doesn't listen.
- Part 1's constraints stay: the safety files name none of this, the app's process
  holds no `rmcp`, tokio or hyper, and `dhruvad mcp` still opens no network socket.
- Dhruva writes the switch and the list. The server writes only in its own folder.
- A key is shown once. It is never stored, logged, put on a command line or in an
  error. Only its hash is kept.
- Refused callers get status 401 and `Refused.`, or no answer. Never why.
- Port 8725, path `/mcp`. Linux only.
- UI in Compact and Comfortable, in Day, Dusk and Night. Say "Dhruva's MCP
  server", never "free". SPDX header on every new file.

## Decided here, and why

| Question | Choice | Why |
|---|---|---|
| What is a VPN | A device that is up, of kind `tun` (not tap), `wireguard` or `ovpn`, with link type `NONE` | The kernel says it over netlink. A name proves nothing. |
| Which address | In 100.64.0.0/10, 10/8, 172.16/12, 192.168/16 or fc00::/7 (Tailscale's fd7a:115c:a1e0::/48 is inside it) | A public address on a tunnel is refused. IPv4 first: easier to type. |
| Carrier NAT in 100.64/10 | Refused unless the device is a tunnel | A 4G modem can have the address and the link type, but not the kind. |
| Which VPN | One with a Tailscale-range address is used by itself. Any other, the person picks | It may be a commercial VPN shared with strangers. |
| Bind to the device | `SO_BINDTODEVICE` as well as the address. If it fails, don't listen | Linux takes a packet for the VPN address from any network. |
| Who may call | Only private addresses that are **not this computer's own** | A VPN provider's port forwarding shows public callers; Funnel shows this computer. |
| VPN drops or changes | Close everything, wait, listen again when it is back | Never fall back to another network. |
| Encryption | Plain HTTP inside the VPN | The VPN encrypts. Rikka's and Kelivo's Android builds allow plain HTTP (below). |
| `tailscale serve` (HTTPS for one's own devices) and Funnel (public) | Both refused, and the page says so | Both come from this computer's own address. Only headers would tell them apart. |
| Sign-in | `Authorization: Bearer <key>`, no OAuth | Authorization is optional in MCP, and OAuth needs a login server. Both apps can send headers. |
| Web pages | Any `Origin` header: 403. `Host` must be the exact address and port. No CORS headers | Apps don't need `Origin`, browsers send it. `Host` stops DNS rebinding. |
| Sessions | None: `legacy_session_mode(false)`, JSON answers | Serves old and new apps, and nothing outlives a removed key. |
| Who runs it | Dhruva starts it, detached | One way on every Linux. A systemd unit would be a second place to turn off. |
| After a restart of the computer | Starts when Dhruva next opens | The page says so. The manual has a user service for an always-on computer. |

**What was checked, 2026-12-28.** With two network namespaces joined by tun devices, a
socket bound to the address alone answered a caller on the other network; bound to
the device too, it refused. A call from the same computer got through both, hence
the own-address rule. `SO_BINDTODEVICE` worked without root (kernel 6.18). `rmcp`
3.17 checks `Origin` only if told to. Rikka's guide shows a Bearer header; Kelivo's
code has headers for each server and a 30-second limit, over the desk's 20. Both
Android manifests allow plain HTTP. No phone was used.

## Review focus

1. **Someone on the marina's Wi-Fi sends packets to the VPN address** through this
   computer's Wi-Fi: no answer. (Task 6)
2. **A program on this computer passes calls on,** such as Tailscale Funnel or an
   SSH tunnel: refused, and the page says so. (Tasks 5 and 6)
3. **Dhruva was updated while the old server still runs:** the new Dhruva replaces
   it. (Task 7)
4. **The VPN restarts with the same name and address:** the old socket is dead, so
   the server must notice the device's new number and listen again. (Task 6)
5. **The switch goes off or the app is removed while an answer is being made:** the
   answer is not sent. (Tasks 3 and 6)

## Files

| File | Holds |
|---|---|
| `crates/dhruva-ai-tools/src/vpn.rs` (new, `gate` feature) | Switch, status, VPN keys |
| `crates/dhruva-ai-tools/src/gate.rs` | + which way an app comes in |
| `crates/dhruva-ai-tools/src/pairing.rs` | + the key Dhruva is waiting for |
| `crates/dhruva-ai-tools/src/desk.rs` | + who is calling |
| `crates/dhruvad/src/net.rs` | Finding the VPN's address |
| `crates/dhruvad/src/guard.rs` | Checks before a call is read, wrong-key count |
| `crates/dhruvad/src/serve.rs` | Listening, limits, start and stop |
| `app/rust/src/{connected_apps.rs,api.rs}` | Switch, starting the server, new key |
| `app/lib/settings/connected_apps_page.dart` | The new parts |

---

### Task 1: Keys, the switch and the list

**Files:** Create `crates/dhruva-ai-tools/src/vpn.rs`. Modify `src/{lib.rs,gate.rs}`.
Test: `tests/{vpn.rs,gate.rs}` in that crate.

**Interfaces — Consumes:** `replace_file`, `is_private`, `lock_file` in `gate.rs`.
**Produces:**

```rust
// gate.rs
pub enum Via { Computer, Vpn }                                  // Default and when missing: Computer
pub struct AppGrant { /* as now */ pub via: Via }               // #[serde(default)]
impl Grants {
    pub fn find(&self, key: &AppKey) -> Option<AppGrant>;       // now only Via::Computer
    pub fn find_vpn(&self, key_sha256: &str) -> Option<AppGrant>; // only Via::Vpn
    pub fn add_vpn(&self, name: &str, key_sha256: &str, allow: Allow) -> Result<AppGrant, GateError>;
}
// vpn.rs
pub struct VpnKey(/* never in Debug text */);
impl VpnKey { pub fn make() -> Result<VpnKey, GateError>; pub fn parse(text: &str) -> Option<VpnKey>;
              pub fn shown(&self) -> String; pub fn sha256(&self) -> String; }
pub struct Switch { pub on: bool, pub device: Option<String> }  // vpn.json in Dhruva's folder; Default: off
pub fn read_switch(dhruva_data: &Path) -> Switch;               // any error: off
pub fn save_switch(dhruva_data: &Path, s: &Switch) -> Result<(), GateError>;
pub enum VpnState { Off, Starting, NoVpn, Choose(Vec<Found>), On { url: String, device: String }, PortInUse, Failed(String) }
pub struct Found { pub device: String, pub address: IpAddr }
pub struct Status { pub v: u32, pub version: String, pub state: VpnState, pub forwarded: bool } // vpn-status.json in the server's folder
pub fn read_status(own_dir: &Path) -> Option<Status>;           // None unless a server holds serve.lock
```

Decided here:
- A key is 28 characters of Crockford base32 in groups of four, 140 random bits,
  because people type it on a phone. `parse` ignores case, spaces and dashes, and
  reads `o` as `0`, `i` and `l` as `1`.
- The hash is SHA-256 of `dhruva-vpn-key:` and the bare key, so it can never match a
  key made on this computer.
- `vpn.json` has mode 0600 and is written like the list. Missing, damaged or
  readable by others means off.

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn key_is_typed_loosely_and_never_in_debug_text()
#[test] fn ten_thousand_keys_differ_and_are_28_characters()
#[test] fn wrong_length_and_other_characters_are_no_key()
#[test] fn a_vpn_key_is_not_found_as_a_computer_key_nor_the_other_way()
#[test] fn a_list_from_part_1_reads_as_computer_apps()
#[test] fn missing_damaged_or_open_switch_is_off()
#[test] fn status_without_a_running_server_is_none()
```

- [ ] **Step 2:** `cargo test -p dhruva-ai-tools --test vpn --test gate`. Expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Over a VPN: keys and the switch`.

### Task 2: The request comes from another device

**Files:** Modify `crates/dhruva-ai-tools/src/pairing.rs`. Test: `tests/pairing.rs`.

**Interfaces — Produces:**

```rust
impl Window { pub fn expect(&self, name: &str, key: &VpnKey) -> Result<(), GateError>; } // replaces an earlier one
pub enum PairingEvent { Request { id: Uuid, name: String, code: String, device: Option<IpAddr> }, Closed }
pub enum Asked { /* as now */ Unknown }
pub fn ask_vpn(dhruva_data: &Path, key_sha256: &str, device: IpAddr) -> Asked;
```

Decided here:
- The socket's question gets an optional `device`. With it, only the hash given to
  `expect` makes a request. Any other hash gets `unknown` and shows nothing, so a
  stranger can't nag. That hash without `device` gets `unknown` too.
- The name is the one the person typed in Dhruva, never one the caller sent.
- **The device is shown by its VPN address.** The VPN app on
  the phone shows the same one. Names would need an outside program.
- An unused key dies with the window: after 10 minutes, or on leaving the page.
- `answer` calls `add_vpn` for a request with a device.

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn the_expected_key_makes_a_request_with_name_and_device()
#[test] fn another_key_is_unknown_and_shows_nothing()
#[test] fn the_expected_key_from_this_computer_is_unknown()
#[test] fn a_new_key_ends_the_earlier_one()
#[test] fn closing_the_window_ends_an_unused_key()
#[test] fn a_yes_adds_a_vpn_app_and_a_no_adds_nothing()
```

- [ ] **Step 2:** `cargo test -p dhruva-ai-tools --test pairing`. Expected: does not compile.
- [ ] **Step 3: Implement.** Part 1's own tests must pass unchanged, apart from the new field.
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Over a VPN: the request shows its device`.

### Task 3: The desk knows who is calling

**Files:** Modify `crates/dhruva-ai-tools/src/desk.rs`. Test: `tests/desk.rs`.

**Interfaces — Consumes:** `find_vpn`, `ask_vpn`, `read_switch`. **Produces:**

```rust
pub enum Caller { Computer, Vpn { key_sha256: String, device: IpAddr } }
pub struct DeskConfig { pub name: Option<String>, /* as now */ }   // None: serves only VPN callers
pub enum Entry { In, Waiting, Out }
impl Desk {
    pub fn call(&self, call: Call) -> Answer;                      // Caller::Computer, as now
    pub fn call_for(&self, caller: &Caller, call: Call) -> Answer;
    pub fn entry(&self, key_sha256: &str, device: IpAddr) -> Entry; // list first, then ask_vpn; opens no reader
}
```

- A VPN caller is let in only while the switch is on **and** the key is in the
  list. Both are read at the start and again before the answer is given.
- On a computer without Dhruva there is no switch: running `serve` is the switch,
  and the list is the server's own, as in part 1.
- A waiting app gets part 1's text with the code. One VPN app may have one call at
  work and one waiting, so it can't take both slots. More get `Still working. Ask
  again in a minute.`

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn vpn_app_gets_the_code_then_an_answer_after_the_yes()
#[test] fn switch_off_halfway_through_a_call_gives_nothing()
#[test] fn removed_halfway_through_a_call_gives_nothing_over_a_vpn()
#[test] fn a_vpn_key_on_this_computer_gives_nothing()
#[test] fn one_vpn_app_can_not_take_both_slots()
#[test] fn an_app_not_let_in_opens_no_reader()
```

- [ ] **Step 2:** `cargo test -p dhruva-ai-tools --features reader --test desk`. Expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Over a VPN: the desk checks each caller`.

### Task 4: Find the VPN's address

**Files:** Create `crates/dhruvad/src/net.rs`. Tests in the same file.

**Interfaces — Consumes:** `Found`. **Produces:**

```rust
pub struct Link { pub index: u32, pub name: String, pub kind: Option<String>, pub link_type: u16, pub up: bool, pub addresses: Vec<IpAddr> }
pub enum Pick { Use { index: u32, device: String, address: IpAddr }, Choose(Vec<Found>), None }
pub fn links() -> io::Result<Vec<Link>>;                          // one netlink dump
pub fn pick(links: &[Link], wanted: Option<&str>) -> Pick;
pub fn may_call(from: IpAddr, own: &[IpAddr]) -> bool;            // private, not ours, not loopback
pub struct Changes; impl Changes { pub fn open() -> io::Result<Changes>; pub async fn next(&mut self); } // link or address events, or 5 s
```

- `kind` is `IFLA_INFO_KIND`. `/sys` can show another namespace's devices.
- A `wanted` device that is gone, or no longer a VPN, gives `None`, never another
  one. IPv4-mapped IPv6 addresses are unwrapped first.

- [ ] **Step 1: Failing tests** on made-up links:

```rust
#[test] fn tailscale_is_picked_by_itself()                  // tun + 100.101.2.3; also fd7a:115c:a1e0::5 alone
#[test] fn wireguard_and_openvpn_wait_for_a_choice()        // kinds wireguard, tun, ovpn with 10.8.0.2
#[test] fn wifi_wired_tap_bridge_and_ppp_are_refused()      // also when named tun0 or tailscale0
#[test] fn carrier_nat_off_a_tunnel_is_refused()            // 100.70.1.2 on: kind None, type NONE; "wwan"; ethernet
#[test] fn public_and_loopback_addresses_on_a_tunnel_are_refused() // also 192.0.0.4 (clat) and fe80::1
#[test] fn a_chosen_device_that_is_gone_is_not_replaced()
#[test] fn callers_public_loopback_or_our_own_are_refused() // also ::ffff:8.8.8.8
```

- [ ] **Step 2:** `cargo test -p dhruvad net`. Expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Over a VPN: find the VPN's own address`.

### Task 5: The guard

**Files:** Create `crates/dhruvad/src/guard.rs`. Tests in the same file.

**Interfaces — Consumes:** `Desk::entry`, `may_call`, `VpnKey`. **Produces:**

```rust
pub struct Tries; // at most 1,024 devices
impl Tries { pub fn ignored(&self, from: IpAddr, now: Instant) -> bool; pub fn wrong(&mut self, from: IpAddr, now: Instant); }
pub enum Verdict { Pass(Caller), Answer(StatusCode) }
pub fn check(head: &http::request::Parts, from: IpAddr, here: SocketAddr, tries: &Mutex<Tries>, entry: impl Fn(&str, IpAddr) -> Entry) -> Verdict;
```

In this order, before any of the body is read:

1. Not `may_call`, or an ignored device: the connection is closed with no answer. A
   call from our own address also sets `forwarded` in the status.
2. `Origin` present in any form, or `Host` not exactly `here`, missing or given
   twice: 403.
3. Path not `/mcp`: 404. Not POST: 405 (this includes a browser's `OPTIONS`).
4. One `Authorization` header with a well-formed key: hash it and ask `entry`. `Out`
   is a wrong key. Missing, given twice or malformed is refused. All of these: 401
   and `Refused.`

- The 20th wrong key within a minute has the device ignored for 10 minutes, also
  with a right key. A malformed key counts. A missing header doesn't: someone who
  forgot it is not guessing.
- When the table is full, the device seen longest ago makes room. The key can't be
  guessed anyway; this is about load.
- `entry` can wait 2 seconds on Dhruva's socket, so it runs off the async threads,
  one unknown key at a time.
- No `WWW-Authenticate` header: it would send apps looking for an OAuth login.

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn no_wrong_malformed_or_double_key_gets_the_same_401()
#[test] fn a_key_in_the_address_line_is_refused()              // /mcp?key=…
#[test] fn a_web_page_is_refused_even_with_the_right_key()     // Origin: http://evil, null, and our own address
#[test] fn a_rebound_host_name_is_refused()                    // Host: evil.example:8725, wrong port, missing, two
#[test] fn twenty_wrong_keys_ignore_that_device_only()         // injected clock; back after 10 minutes
#[test] fn nineteen_a_minute_is_not_ignored()
#[test] fn a_million_devices_take_bounded_memory()             // length never over 1,024
#[test] fn our_own_address_is_dropped_and_noted()
```

- [ ] **Step 2:** `cargo test -p dhruvad guard`. Expected: does not compile.
- [ ] **Step 3: Implement.** Never log a header.
- [ ] **Step 4:** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `Over a VPN: the guard before every call`.

### Task 6: `dhruvad serve`

**Files:** Create `crates/dhruvad/src/serve.rs`,
`crates/dhruvad/tests/{serve.rs,two_devices.rs}`. Modify
`crates/dhruvad/{Cargo.toml,src/main.rs,src/mcp.rs}`, `.github/workflows/rust.yml`.

**Interfaces — Consumes:** Tasks 1 to 5; part 1's MCP handler, which now takes
`(Arc<Desk>, Caller)`. **Produces:**

```
dhruvad serve [--device wg0] [--port 8725] [--charts DIR]… [--tides DIR]… [--dhruva-data DIR]
dhruvad allow --vpn --name "My phone" [--routes] [--position]     # only where Dhruva isn't set up; prints the key once
```

```rust
pub struct ServeConfig { pub desk: DeskConfig, pub device: Option<String>, pub port: u16 }
pub fn listen_on(index: u32, device: &str, at: SocketAddr) -> io::Result<TcpListener>;
pub async fn run(cfg: ServeConfig) -> ExitCode;
```

Decided here:
- **Starting:** `setsid`, nice 10, take `serve.lock` in the server's folder. If it is
  held, exit 0. Where Dhruva is set up and the switch is off, print `Turn on Allow
  over a VPN in Dhruva, Settings › Connected apps.` and exit 0.
- **Listening:** `listen_on` sets `SO_BINDTODEVICE`, reads it back, binds the address
  and checks the device still has number `index`. Any failure means no listening.
- **A changed VPN:** on each `Changes` event pick again. If the number, name or
  address differs, close the listener and every connection, then listen on the new
  pick or say `NoVpn`.
- **Turning off:** the switch is read four times a second. Off: close every
  connection and exit 0 within a second. Task 3 already holds back answers.
- **Limits:** 16 connections, 4 for each device; more are closed. Request line and
  headers 16 KiB in 5 seconds; body 64 KiB in 10 seconds; whole call 60 seconds,
  sending included; an idle connection closes after 30 seconds. Header limits go in
  hyper; the body is collected before `rmcp` sees it.
- **`rmcp`:** one `StreamableHttpService` for each call, holding its `Caller`, with
  `NeverSessionManager`, `with_legacy_session_mode(false)`,
  `with_json_response(true)`, `with_allowed_hosts([here])`,
  `enforce_origin_validation()` and `with_max_request_body_bytes(65536)`. The guard
  checks first; these are a second lock.
- A waiting app gets the tool list too. It holds nothing private, and phone apps
  read it when a server is added.

**Two devices without two devices.** `two_devices.rs` makes two network namespaces,
each with a VPN (`ts0`, a tun device in 100.64.0.0/24) and a second network
(`other0`, 192.168.9.0/24), and copies packets between the pairs. It runs only with
`DHRUVA_TEST_NETNS=1`, because it needs `/dev/net/tun` and the right to make
namespaces.

- [ ] **Step 1: Failing tests.** In `serve.rs`. Where calls are made, the test gives its own listener on loopback and its own `may_call`, through a hidden hook the command line can't reach:

```rust
#[test] fn old_handshake_and_new_form_both_answer()      // 2025-11-25 and 2026-07-28 over HTTP
#[test] fn tool_list_is_the_same_as_over_stdio()
#[test] fn big_slow_and_silent_callers_are_cut_off()     // 65 KiB body, chunked too; one byte a second; nothing
#[test] fn five_connections_from_one_device_leave_room_for_others()
#[test] fn off_ends_the_process_in_a_second()            // with a call at work: no answer comes
#[test] fn second_server_leaves_the_first_alone()
#[test] fn killed_server_leaves_no_status_behind()
#[test] fn no_key_in_output_status_or_look_ups()         // the key's text and its hash
#[test] fn without_a_vpn_nothing_listens()               // the program's sockets against /proc/net/tcp and tcp6
```

  In `two_devices.rs`, with the real program:

```rust
#[test] fn the_other_device_connects_after_a_yes()       // request shows 100.64.0.2; Allow; tides answer
#[test] fn the_other_network_gets_no_answer()            // to 100.64.0.1 through other0
#[test] fn this_computer_itself_is_refused_and_noted()
#[test] fn vpn_down_closes_and_up_listens_again()
#[test] fn a_new_device_of_the_same_name_is_noticed()    // same name and address, new number
#[test] fn a_changed_address_moves_the_server()
```

- [ ] **Step 2:** `cargo test -p dhruvad --test serve`, then `DHRUVA_TEST_NETNS=1 cargo test -p dhruvad --test two_devices -- --test-threads=1`. Expected: does not compile.
- [ ] **Step 3: Implement.** In `rust.yml` build the test, then run it with `sudo` and `DHRUVA_TEST_NETNS=1`. With that set, a missing `/dev/net/tun` must fail, not skip.
- [ ] **Step 4:** Same commands, then `cargo test -p dhruvad`. Expected: PASS, with part 1's `opens_no_network_socket` unchanged.
- [ ] **Step 5: Commit** `Dhruva's MCP server over a VPN`.

### Task 7: The switch and the key, in Dhruva

**Files:** Modify `app/rust/src/{connected_apps.rs,api.rs}`,
`app/lib/engine/engine_api.dart`,
`app/packages/dhruva_fakes/lib/fake_engine_api.dart`,
`app/lib/settings/{connected_apps_page.dart,settings_summary.dart}`; generated Dart
through `flutter_rust_bridge_codegen generate`. Test:
`app/test/connected_apps_vpn_test.dart` and Rust tests in `connected_apps.rs`.

**Interfaces — Produces** on `EngineApi`:

```dart
Future<VpnStatus> vpnStatus();                         // state, url, device, choices, forwarded
Future<void> setVpnAllowed(bool on, {String? device});
Future<String> newVpnKey(String name);                 // after openGate(); the only time the key exists here
// ConnectedApp gains: bool overVpn;  GateEvent gains: String? device
```

Decided here:
- **On:** save the switch, then start `dhruvad serve` with no open files of
  Dhruva's, output to nowhere, on its own thread. A thread waits for it, so no dead
  process is left.
- **Off:** save the switch, then wait up to 2 seconds for `serve.lock`. If it is
  still held: `Dhruva's MCP server did not stop. Restart this computer.`
- **When Dhruva opens** with the switch on: start it if none runs. If its `version`
  isn't this Dhruva's, turn it off, wait, and start the new one. All after the engine
  is up and off its locks, so it can't delay a restored watch.
- Turning it off keeps the apps in the list. Turning it on lets them in again; the
  page says so.

The page, under the list and above the closing note:

```
 Allow over a VPN                              (off)
   Lets AI apps on your other devices ask, over your own VPN.

 on:   On 100.101.2.3 (tailscale0). Works with Dhruva closed,
       until this computer restarts.
 none: No VPN found. Turn on Tailscale or another VPN.
 many: Which VPN is your own?   [ wg0  10.8.0.2 ]  [ tun0  10.9.0.6 ]
```

After **Connect an AI app** with the switch on: `[ On this computer ]`
`[ On another device ]`. The second asks for a name (`Phone app`), then:

```
 In the AI app on your phone, add an MCP server (Streamable HTTP):
 Address   http://100.101.2.3:8725/mcp                  [ Copy ]
 Header    Authorization
 Value     Bearer 7k3m-q2xd-…                           [ Copy ]
 This key is shown once. Open for 9:42. Waiting for the app…
```

Then part 1's request, with `From 100.101.2.4. Check it in the phone's VPN app.`

- `forwarded` shows: `Something on this computer, such as Tailscale Funnel, is
  passing calls on to Dhruva. They are refused. Turn it off.`
- `PortInUse` shows: `Another program is using port 8725.` The other failures:
  `Dhruva's MCP server stopped. Turn this off and on again.`
- An app that came over the VPN has `Over a VPN` under its name, or `Over a VPN,
  which is off`.

- [ ] **Step 1: Failing tests,** each in Compact and Comfortable:

```dart
testWidgets('the switch is off at first and no address shows')
testWidgets('each state shows its own line')
testWidgets('a VPN that is not Tailscale waits for the tap')
testWidgets('another device: name, then address, header and key')
testWidgets('the key is gone after leaving, allowing or time out')
testWidgets('the request shows the name, code and device, switches off')
testWidgets('turning off asks nothing and marks the apps')
testWidgets('a forwarded call is told')
testWidgets('key and address wrap at text scale 2, buttons stay')
testWidgets('no white at night, tap targets hold')          // Day, Dusk, Night
```

  In Rust: `vpn_calls_take_no_engine_lock`,
  `opening_with_the_switch_on_does_not_delay_a_restored_watch`,
  `an_older_server_is_replaced`, `off_waits_for_the_server_to_go`,
  `server_goes_on_when_dhruva_closes`, `the_child_holds_no_file_of_dhruvas`.
- [ ] **Step 2:** `cd app && flutter test -j 1 test/connected_apps_vpn_test.dart`. Expected: FAIL, no `Allow over a VPN`.
- [ ] **Step 3: Implement.** Poll `vpnStatus` once a second, only while the page is in sight.
- [ ] **Step 4:** Same command, `test/connected_apps_test.dart`, `cargo test -p dhruva_bridge connected_apps`, `flutter analyze`. Expected: PASS.
- [ ] **Step 5: Commit** `Settings: Allow over a VPN`.

### Task 8: Alarms beside a flood, and the words

**Files:** Modify `docs/user/connected-apps.md`, `docs/privacy.md`, `CLAUDE.md`
(layout), `app/assets/licences/rust_crates.txt`, `.github/workflows/rust.yml`. Test:
`crates/dhruvad/tests/alarms_beside_serve.rs`.

- [ ] **Step 1: Failing test.** `alarms_on_time_while_serve_is_flooded`: an engine with an anchor watch, a MOB and a followed route; `serve` on loopback under 200 callers with right, wrong and half-sent calls. Each alarm comes within its usual time.
- [ ] **Step 2:** `cargo test -p dhruvad --test alarms_beside_serve`. Expected: FAIL until the test's helpers exist, then PASS. A late alarm is Sev 1.
- [ ] **Step 3: CI.** In `rust.yml`, extend part 1's check so the bridge's tree also holds no `hyper` or `netlink-sys`. Run `tools/rust-licences/rust_licences.py`, commit the list.
- [ ] **Step 4: Manual.** Turn it on; what to enter in Rikka and Kelivo; a lost phone (**Remove**, and take it off the VPN); after a restart; a systemd user service for an always-on computer; a computer without Dhruva. Also: `Never use Tailscale Funnel: it is public. Dhruva refuses calls that come through it.` And: the Claude and ChatGPT phone apps can't use this (design §7).
- [ ] **Step 5: Privacy page:** nothing listens until the switch is on; what an allowed app reads goes to the phone, and from there may go to its own AI service.
- [ ] **Step 6: Commit** `Over a VPN: manual and privacy`.

### Task 9: Security review

By someone who built none of it. No merge before it is done.

- [ ] **Step 1:** Run the `security-review` skill on the branch. Read every line of `net.rs`, `guard.rs`, `serve.rs` and `vpn.rs`.
- [ ] **Step 2: Attack it** with the two-namespace setup:
  - every tool with no key, a wrong key, a waiting key, a removed key, and the switch off;
  - from the other network, from this computer, and with a public source address;
  - a browser page doing `fetch` in each mode, and a rebound name;
  - `Content-Length` with `Transfer-Encoding`, two `Host` headers, an absolute request line, HTTP/2 without upgrade, 100 calls on one connection;
  - `subscriptions/listen`, `GET`, `DELETE` and a made-up `Mcp-Session-Id`.
- [ ] **Step 3:** Search output, status, look-ups, `/proc/<pid>/cmdline` and the environment for a key. Run `cargo audit` on the new crates.
- [ ] **Step 4:** On a real computer with Wi-Fi and Tailscale on, scan its Wi-Fi address with `nmap -p 8725` from another device. Expected: closed.
- [ ] **Step 5:** Any answer without a yes, or on another network, is Sev 1. Fix it with a failure-path test. File Sev 3 findings.
- [ ] **Step 6: Commit** the fixes, one for each finding.

### Task 10: Try it with real phones

**Needs a person** with a Linux computer, an Android phone and a VPN. The design put
this first. It goes last because both apps' source answers its question: plain HTTP
and headers are allowed. Until it is done, part 3 is not proven on a phone.

- [ ] **Step 1:** Over Tailscale, connect Rikka and Kelivo from the page's words alone. Ask for high water at a port and a chart picture.
- [ ] **Step 2:** Turn the phone's Wi-Fi off, so it is on mobile data. Then try with Dhruva closed, the switch off, the app removed, and Tailscale off and on.
- [ ] **Step 3:** Repeat the first step once over plain WireGuard. Turn on Funnel for port 8725 for a minute and call it from outside: refused, and the page says so. Turn it off.
- [ ] **Step 4:** Write what happened in `docs/superpowers/plans/2026-12-28-ai-part-3-trial.md`. If an app insists on HTTPS, stop and plan `tailscale serve` on its own; don't loosen the own-address rule.
- [ ] **Step 5: Commit** `Over a VPN: trial notes`.

## What can't be tested here

| Not tested here | What stands in | Left for |
|---|---|---|
| Two real devices on a VPN | Two namespaces joined by tun devices | Task 10 |
| Rikka and Kelivo | Raw HTTP in the old and new forms, their source | Task 10 |
| Real WireGuard, OpenVPN, a 4G modem | Made-up links in Task 4 | Task 10 (WireGuard); the others stay unproven |
| Tailscale Funnel | A call from the same computer | Tasks 9 and 10 |

## Order

1 → 2 → 3, with 4 beside them; then 5 → 6 → 7 → 8 → 9 → 10. One branch and one PR.
If part 2 lands first, its drafts work over the VPN with no change here: they go
through the same desk, with the app's name, and are approved in Dhruva.

## Left out on purpose

HTTPS, `tailscale serve`, OAuth and the old HTTP+SSE transport. A QR code and device
names. Tying a key to one address, since some VPNs change them. More than one VPN at
a time. Tailscale without a network device (userspace mode). A server on Android.
