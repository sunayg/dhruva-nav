// SPDX-License-Identifier: GPL-3.0-or-later

//! What every call over the VPN passes before any of its body is read. In
//! doubt it is refused, and never told why. Nothing here writes a header
//! anywhere: one holds the key.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use http::header::{AUTHORIZATION, HOST, ORIGIN};
use http::request::Parts;
use http::{Method, StatusCode};

use dhruva_ai_tools::desk::{Caller, Entry};
use dhruva_ai_tools::vpn::VpnKey;

use crate::net::may_call;

/// The only path there is.
const PATH: &str = "/mcp";
/// This many wrong keys within [`WRONG_WITHIN`] have a device ignored.
const MOST_WRONG: usize = 20;
const WRONG_WITHIN: Duration = Duration::from_secs(60);
const IGNORED_FOR: Duration = Duration::from_secs(10 * 60);
/// How long Dhruva saying it is busy is not asked about again.
const BUSY_FOR: Duration = Duration::from_secs(1);
/// Devices remembered. The key can't be guessed anyway: this is about load.
const MOST_DEVICES: usize = 1024;

#[derive(Default)]
struct Device {
    /// When its latest wrong keys came.
    wrong: VecDeque<Instant>,
    ignored_until: Option<Instant>,
    /// Its latest wrong key.
    seen: Option<Instant>,
}

/// The wrong keys of each device, at most [`MOST_DEVICES`] of them.
#[derive(Default)]
pub struct Tries {
    devices: HashMap<IpAddr, Device>,
    /// The same devices, the one seen longest ago first.
    seen: BTreeSet<(Instant, IpAddr)>,
    /// Until when a device's key is not asked about, at most
    /// [`MOST_DEVICES`] of them.
    busy: HashMap<(IpAddr, String), Instant>,
}

impl Tries {
    /// Whether nothing from `from` is answered now.
    pub fn ignored(&self, from: IpAddr, now: Instant) -> bool {
        self.devices
            .get(&from.to_canonical())
            .and_then(|d| d.ignored_until)
            .is_some_and(|until| now < until)
    }

    /// Whether Dhruva was busy about this key of `from` just now.
    fn busy(&self, from: IpAddr, key_sha256: &str, now: Instant) -> bool {
        self.busy
            .get(&(from, key_sha256.to_string()))
            .is_some_and(|until| now < *until)
    }

    fn was_busy(&mut self, from: IpAddr, key_sha256: String, now: Instant) {
        if self.busy.len() >= MOST_DEVICES {
            self.busy.retain(|_, until| now < *until);
        }
        if self.busy.len() >= MOST_DEVICES {
            self.busy.clear();
        }
        self.busy.insert((from, key_sha256), now + BUSY_FOR);
    }

    /// Count a wrong key from `from`.
    pub fn wrong(&mut self, from: IpAddr, now: Instant) {
        let from = from.to_canonical();
        if self.devices.len() >= MOST_DEVICES
            && !self.devices.contains_key(&from)
            && let Some((_, longest_ago)) = self.seen.pop_first()
        {
            self.devices.remove(&longest_ago);
        }
        let device = self.devices.entry(from).or_default();
        if let Some(before) = device.seen.replace(now) {
            self.seen.remove(&(before, from));
        }
        self.seen.insert((now, from));
        if device.ignored_until.is_some_and(|until| now < until) {
            return;
        }
        device
            .wrong
            .retain(|at| now.saturating_duration_since(*at) < WRONG_WITHIN);
        device.wrong.push_back(now);
        if device.wrong.len() >= MOST_WRONG {
            device.wrong.clear();
            device.ignored_until = Some(now + IGNORED_FOR);
        }
    }
}

/// What to do with a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Pass(Caller),
    /// Refuse it with this status.
    Answer(StatusCode),
    /// Close the connection with no answer. `forwarded`: the call came from
    /// this computer itself, so a program here passed it on.
    Close {
        forwarded: bool,
    },
}

/// Judge a call from `from` to `here` by its head alone. `own` is every
/// address of this computer. `entry` may wait for Dhruva for 2 seconds: run
/// this off the async threads.
pub fn check(
    head: &Parts,
    from: IpAddr,
    here: SocketAddr,
    own: &[IpAddr],
    tries: &Mutex<Tries>,
    entry: impl Fn(&str, IpAddr) -> Entry,
) -> Verdict {
    let from = from.to_canonical();
    let ignored = || lock(tries).ignored(from, Instant::now());
    let ours = from.is_loopback()
        || from == here.ip().to_canonical()
        || own.iter().any(|a| a.to_canonical() == from);
    if ours || !may_call(from, own) {
        return Verdict::Close { forwarded: ours };
    }
    if ignored() {
        return Verdict::Close { forwarded: false };
    }

    // A web page sends `Origin`, and one that had its own name point here
    // sends that name. A whole address in the request line could name another
    // host than `Host` does.
    let mut hosts = head.headers.get_all(HOST).iter();
    let host = hosts.next().map(|h| h.as_bytes());
    if head.headers.contains_key(ORIGIN)
        || host != Some(here.to_string().as_bytes())
        || hosts.next().is_some()
        || head.uri.scheme().is_some()
        || head.uri.authority().is_some()
    {
        return Verdict::Answer(StatusCode::FORBIDDEN);
    }
    // Nothing is taken from the address line, so nothing may be in it.
    if head.uri.path() != PATH || head.uri.query().is_some() {
        return Verdict::Answer(StatusCode::NOT_FOUND);
    }
    if head.method != Method::POST {
        return Verdict::Answer(StatusCode::METHOD_NOT_ALLOWED);
    }

    let refused = Verdict::Answer(StatusCode::UNAUTHORIZED);
    let mut sent = head.headers.get_all(AUTHORIZATION).iter();
    // Someone who forgot the key is not guessing.
    let Some(first) = sent.next() else {
        return refused;
    };
    let key = match sent.next() {
        None => bearer(first.as_bytes()),
        Some(_) => None,
    };
    if let Some(key) = key {
        let key_sha256 = key.sha256();
        if lock(tries).busy(from, &key_sha256, Instant::now()) {
            return refused;
        }
        // The table is not held here: Dhruva may take its time.
        match entry(&key_sha256, from) {
            // It may have got itself ignored meanwhile.
            Entry::In | Entry::Waiting if ignored() => {
                return Verdict::Close { forwarded: false };
            }
            Entry::In | Entry::Waiting => {
                return Verdict::Pass(Caller::Vpn {
                    key_sha256,
                    device: from,
                });
            }
            // Not in, and not a wrong key.
            Entry::Busy => {
                lock(tries).was_busy(from, key_sha256, Instant::now());
                return refused;
            }
            Entry::Out => {}
        }
    }
    lock(tries).wrong(from, Instant::now());
    refused
}

/// The key of `Bearer <key>`.
fn bearer(value: &[u8]) -> Option<VpnKey> {
    let (scheme, key) = std::str::from_utf8(value).ok()?.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| VpnKey::parse(key))?
}

fn lock(tries: &Mutex<Tries>) -> std::sync::MutexGuard<'_, Tries> {
    tries.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use http::Request;

    use super::*;

    const HERE: &str = "100.101.2.3:8725";
    const PHONE: &str = "100.101.2.4";
    const RIGHT: &str = "7K3M-7K3M-7K3M-7K3M-7K3M-7K3M-7K3M";
    const WRONG: &str = "0000-0000-0000-0000-0000-0000-0000";

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn here() -> SocketAddr {
        HERE.parse().unwrap()
    }

    /// A call as an app makes it, with `headers` after `Host`.
    fn head(method: &str, uri: &str, headers: &[(&str, &str)]) -> Parts {
        let mut call = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            call = call.header(*name, *value);
        }
        call.body(()).unwrap().into_parts().0
    }

    fn with_key(key: &str) -> Parts {
        let bearer = format!("Bearer {key}");
        head(
            "POST",
            "/mcp",
            &[("host", HERE), ("authorization", &bearer)],
        )
    }

    /// Only [`RIGHT`] is let in.
    fn entry(hash: &str, _: IpAddr) -> Entry {
        match hash == VpnKey::parse(RIGHT).unwrap().sha256() {
            true => Entry::In,
            false => Entry::Out,
        }
    }

    fn checked(head: &Parts, from: &str, tries: &Mutex<Tries>) -> Verdict {
        let own = [here().ip(), ip("192.168.1.20")];
        check(head, ip(from), here(), &own, tries, entry)
    }

    fn once(head: &Parts) -> Verdict {
        checked(head, PHONE, &Mutex::default())
    }

    fn pass() -> Verdict {
        Verdict::Pass(Caller::Vpn {
            key_sha256: VpnKey::parse(RIGHT).unwrap().sha256(),
            device: ip(PHONE),
        })
    }

    fn answer(status: StatusCode) -> Verdict {
        Verdict::Answer(status)
    }

    fn closed() -> Verdict {
        Verdict::Close { forwarded: false }
    }

    #[test]
    fn a_right_key_passes_and_a_waiting_one_too() {
        assert_eq!(once(&with_key(RIGHT)), pass());
        // However it was typed, and whatever the scheme's case.
        let typed = RIGHT.replace('-', "").to_lowercase();
        let bearer = format!("bearer  {typed}");
        let call = head(
            "POST",
            "/mcp",
            &[("host", HERE), ("authorization", &bearer)],
        );
        assert_eq!(once(&call), pass());
        // Dhruva shows its request: it may see the tools and hear the code.
        let waiting = check(
            &with_key(RIGHT),
            ip(PHONE),
            here(),
            &[],
            &Mutex::default(),
            |_, _| Entry::Waiting,
        );
        assert_eq!(waiting, pass());
    }

    #[test]
    fn no_wrong_malformed_or_double_key_gets_the_same_401() {
        let refused = answer(StatusCode::UNAUTHORIZED);
        let right = format!("Bearer {RIGHT}");
        let cases: [&[&str]; 10] = [
            &[],
            &["Bearer 0000-0000-0000-0000-0000-0000-0000"],
            &["Bearer short"],
            &["Bearer "],
            &["Bearer"],
            &[""],
            &[RIGHT],
            &["Basic 7K3M7K3M7K3M7K3M7K3M7K3M7K3M"],
            &[&right, &right],
            &[&right, "Bearer short"],
        ];
        for case in cases {
            let mut headers = vec![("host", HERE)];
            headers.extend(case.iter().map(|v| ("authorization", *v)));
            assert_eq!(once(&head("POST", "/mcp", &headers)), refused, "{case:?}");
        }
        let mut call = with_key(RIGHT);
        let bytes = http::HeaderValue::from_bytes(b"Bearer \xff").unwrap();
        call.headers.insert(AUTHORIZATION, bytes);
        assert_eq!(once(&call), refused);
    }

    #[test]
    fn a_key_in_the_address_line_is_refused() {
        for uri in [format!("/mcp?key={RIGHT}"), "/mcp?".into()] {
            let call = head("POST", &uri, &[("host", HERE)]);
            assert_eq!(once(&call), answer(StatusCode::NOT_FOUND), "{uri}");
            let mut call = with_key(RIGHT);
            call.uri = uri.parse().unwrap();
            assert_eq!(once(&call), answer(StatusCode::NOT_FOUND), "{uri}");
        }
    }

    #[test]
    fn another_path_or_method_is_refused() {
        for path in ["/", "/mcp/", "/MCP", "/mcp/x", "/sse", "*"] {
            let mut call = with_key(RIGHT);
            call.uri = path.parse().unwrap();
            assert_eq!(once(&call), answer(StatusCode::NOT_FOUND), "{path}");
        }
        for method in ["GET", "OPTIONS", "DELETE", "PUT", "HEAD", "post"] {
            let call = head(method, "/mcp", &[("host", HERE)]);
            let want = answer(StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(once(&call), want, "{method}");
        }
    }

    #[test]
    fn a_web_page_is_refused_even_with_the_right_key() {
        for origin in ["http://evil", "null", "", "http://100.101.2.3:8725", HERE] {
            let mut call = with_key(RIGHT);
            call.headers.insert("origin", origin.parse().unwrap());
            assert_eq!(once(&call), answer(StatusCode::FORBIDDEN), "{origin}");
        }
        // Also what a browser asks first.
        let call = head("OPTIONS", "/mcp", &[("host", HERE), ("origin", "null")]);
        assert_eq!(once(&call), answer(StatusCode::FORBIDDEN));
    }

    #[test]
    fn a_rebound_host_name_is_refused() {
        let forbidden = answer(StatusCode::FORBIDDEN);
        let right = format!("Bearer {RIGHT}");
        let cases: [&[&str]; 8] = [
            &[],
            &["evil.example:8725"],
            &["100.101.2.3:80"],
            &["100.101.2.3"],
            &["100.101.2.4:8725"],
            &["100.101.2.3:8725."],
            &[HERE, HERE],
            &[HERE, "evil.example:8725"],
        ];
        for hosts in cases {
            let mut headers = vec![("authorization", right.as_str())];
            headers.extend(hosts.iter().map(|h| ("host", *h)));
            let call = head("POST", "/mcp", &headers);
            assert_eq!(once(&call), forbidden, "{hosts:?}");
        }
        // A whole address in the request line says another host than `Host`.
        for uri in [
            "http://evil.example:8725/mcp",
            "http://100.101.2.3:8725/mcp",
        ] {
            let mut call = with_key(RIGHT);
            call.uri = uri.parse().unwrap();
            assert_eq!(once(&call), forbidden, "{uri}");
        }
        // IPv6 is written in brackets.
        let v6: SocketAddr = "[fd7a:115c:a1e0::5]:8725".parse().unwrap();
        let mut call = with_key(RIGHT);
        call.headers
            .insert("host", "[fd7a:115c:a1e0::5]:8725".parse().unwrap());
        let phone = ip("fd7a:115c:a1e0::6");
        let got = check(&call, phone, v6, &[v6.ip()], &Mutex::default(), entry);
        assert!(matches!(got, Verdict::Pass(_)), "{got:?}");
    }

    #[test]
    fn nothing_but_the_key_is_looked_up() {
        // What is refused earlier never reaches Dhruva.
        let asked = Cell::new(0);
        let ask = |_: &str, _: IpAddr| {
            asked.set(asked.get() + 1);
            Entry::In
        };
        let mut page = with_key(RIGHT);
        page.headers.insert("origin", "null".parse().unwrap());
        let no_key = head("POST", "/mcp", &[("host", HERE)]);
        for (call, from) in [
            (&page, PHONE),
            (&no_key, PHONE),
            (&with_key(RIGHT), "8.8.8.8"),
            (&with_key("short"), PHONE),
        ] {
            check(call, ip(from), here(), &[], &Mutex::default(), ask);
        }
        assert_eq!(asked.get(), 0);
    }

    #[test]
    fn our_own_address_is_dropped_and_noted() {
        let call = with_key(RIGHT);
        let noted = Verdict::Close { forwarded: true };
        for from in [
            "100.101.2.3",
            "::ffff:100.101.2.3",
            "192.168.1.20",
            "127.0.0.1",
            "::1",
        ] {
            assert_eq!(checked(&call, from, &Mutex::default()), noted, "{from}");
        }
        // Our own also when the list of addresses lacks it.
        let got = check(&call, here().ip(), here(), &[], &Mutex::default(), entry);
        assert_eq!(got, noted);
        // Strangers from outside are dropped, but nothing here passed them on.
        for from in ["8.8.8.8", "2001:db8::1", "169.254.1.1"] {
            assert_eq!(checked(&call, from, &Mutex::default()), closed(), "{from}");
        }
    }

    #[test]
    fn a_busy_dhruva_refuses_counts_nothing_and_is_left_alone() {
        let tries = Mutex::new(Tries::default());
        let asked = Cell::new(0);
        let busy = |_: &str, _: IpAddr| {
            asked.set(asked.get() + 1);
            Entry::Busy
        };
        let ask = |from: &str, key: &str| {
            let got = check(&with_key(key), ip(from), here(), &[], &tries, busy);
            assert_eq!(got, answer(StatusCode::UNAUTHORIZED));
            asked.get()
        };
        for _ in 0..100 {
            assert_eq!(ask(PHONE, RIGHT), 1, "once within a second");
        }
        // Another key or device is another question.
        assert_eq!(ask(PHONE, WRONG), 2);
        assert_eq!(ask("100.101.2.9", RIGHT), 3);
        // No key was counted as wrong, and after a second it is asked again.
        std::thread::sleep(BUSY_FOR);
        assert_eq!(checked(&with_key(RIGHT), PHONE, &tries), pass());
    }

    #[test]
    fn what_was_busy_takes_bounded_memory() {
        let now = Instant::now();
        let mut tries = Tries::default();
        for n in 0..5000 {
            tries.was_busy(ip(PHONE), n.to_string(), now);
            assert!(tries.busy.len() <= MOST_DEVICES);
        }
    }

    fn minutes(n: u64) -> Duration {
        Duration::from_secs(60 * n)
    }

    #[test]
    fn twenty_wrong_keys_ignore_that_device_only() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let (phone, other) = (ip(PHONE), ip("100.101.2.9"));
        let mut tries = Tries::default();
        for i in 0..20 {
            assert!(!tries.ignored(phone, start + second * i), "{i}");
            tries.wrong(phone, start + second * i);
        }
        let last = start + second * 19;
        assert!(tries.ignored(phone, last));
        assert!(tries.ignored(ip("::ffff:100.101.2.4"), last));
        assert!(!tries.ignored(other, last));
        // More wrong keys meanwhile don't make it longer.
        tries.wrong(phone, last + minutes(5));
        assert!(tries.ignored(phone, last + minutes(10) - second));
        assert!(!tries.ignored(phone, last + minutes(10)));
        // And it starts from nothing again.
        tries.wrong(phone, last + minutes(10));
        assert!(!tries.ignored(phone, last + minutes(10)));

        // Through the guard: closed also with a right key, others served.
        let tries = Mutex::new(Tries::default());
        for i in 0..20 {
            let call = with_key(if i % 2 == 0 { WRONG } else { "short" });
            let got = checked(&call, PHONE, &tries);
            assert_eq!(got, answer(StatusCode::UNAUTHORIZED), "{i}");
        }
        assert_eq!(checked(&with_key(RIGHT), PHONE, &tries), closed());
        let got = checked(&with_key(RIGHT), "100.101.2.9", &tries);
        assert!(matches!(got, Verdict::Pass(_)), "{got:?}");
    }

    #[test]
    fn a_missing_key_is_not_a_guess() {
        let tries = Mutex::new(Tries::default());
        let call = head("POST", "/mcp", &[("host", HERE)]);
        for _ in 0..100 {
            checked(&call, PHONE, &tries);
        }
        assert_eq!(checked(&with_key(RIGHT), PHONE, &tries), pass());
    }

    #[test]
    fn a_right_key_is_dropped_if_its_device_got_ignored_meanwhile() {
        let tries = Mutex::new(Tries::default());
        // The wrong keys come on other connections while Dhruva is asked, so
        // the table must not be held then.
        let got = check(&with_key(RIGHT), ip(PHONE), here(), &[], &tries, |_, _| {
            let mut tries = tries.try_lock().expect("not held");
            for _ in 0..20 {
                tries.wrong(ip(PHONE), Instant::now());
            }
            Entry::In
        });
        assert_eq!(got, closed());
    }

    #[test]
    fn nineteen_a_minute_is_not_ignored() {
        let start = Instant::now();
        let phone = ip(PHONE);
        let mut tries = Tries::default();
        for minute in 0..5 {
            for _ in 0..19 {
                tries.wrong(phone, start + minutes(minute));
            }
            assert!(!tries.ignored(phone, start + minutes(minute)), "{minute}");
        }
        // The 20th counts while the first is under a minute old.
        let late = start + minutes(4) + Duration::from_millis(59_999);
        tries.wrong(phone, late);
        assert!(tries.ignored(phone, late));
    }

    #[test]
    fn a_million_devices_take_bounded_memory() {
        let start = Instant::now();
        let mut tries = Tries::default();
        let kept = ip("10.255.255.254");
        for n in 0..1_000_000_u32 {
            let now = start + Duration::from_micros(n.into());
            tries.wrong(IpAddr::V4((0x0a00_0000 + n).into()), now);
            // Seen again and again, so never the one seen longest ago.
            if n % 500 == 0 {
                tries.wrong(kept, now);
            }
            assert!(tries.devices.len() <= 1024);
            assert_eq!(tries.devices.len(), tries.seen.len());
        }
        assert_eq!(tries.devices.len(), 1024);
        assert!(tries.ignored(kept, start + Duration::from_secs(1)));
        assert!(!tries.devices.contains_key(&ip("10.0.0.0")));
    }
}
