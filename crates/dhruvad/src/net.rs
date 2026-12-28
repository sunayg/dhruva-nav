// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the VPN's own address: the only one Dhruva's MCP server may listen
//! on. What a device is called proves nothing, so the kernel is asked what it
//! is. In doubt there is no VPN.

use std::future::poll_fn;
use std::io;
use std::net::IpAddr;
use std::time::Duration;

use netlink_packet_core::{
    NLM_F_DUMP, NLM_F_DUMP_INTR, NLM_F_REQUEST, NetlinkMessage, NetlinkPayload,
};
use netlink_packet_route::RouteNetlinkMessage;
use netlink_packet_route::address::{AddressAttribute, AddressMessage};
use netlink_packet_route::link::{LinkAttribute, LinkFlags, LinkInfo, LinkMessage};
use netlink_sys::protocols::NETLINK_ROUTE;
use netlink_sys::{AsyncSocket, Socket, SocketAddr, TokioSocket};
use rustix::io::Errno;
use tokio::time::{Instant as Deadline, sleep, timeout_at};

use dhruva_ai_tools::vpn::Found;

/// The link type of a device that carries bare IP packets, as a tunnel does.
const ARPHRD_NONE: u16 = 65534;
/// The kinds of device that are a VPN. A tap is also `tun`, but its link type
/// is Ethernet's.
const VPN_KINDS: [&str; 3] = ["tun", "wireguard", "ovpn"];
/// The kernel's groups for changed links, IPv4 and IPv6 addresses.
const GROUPS: [u32; 3] = [1, 5, 9];
/// Look again this often, whatever the kernel says.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Dumps tried while the devices keep changing under them.
const TRIES: u32 = 3;
/// Messages taken from [`Changes`] in one go.
const MOST_AT_ONCE: u32 = 1024;

/// A network device of this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub index: u32,
    pub name: String,
    pub kind: Option<String>,
    pub link_type: u16,
    pub up: bool,
    pub addresses: Vec<IpAddr>,
}

/// Where to listen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    Use {
        index: u32,
        device: String,
        address: IpAddr,
    },
    /// The person has to say which VPN is their own.
    Choose(Vec<Found>),
    None,
}

/// Every network device, with this computer's addresses on it.
pub fn links() -> io::Result<Vec<Link>> {
    let mut tries = 1;
    loop {
        match dump_links() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted && tries < TRIES => tries += 1,
            done => return done,
        }
    }
}

fn dump_links() -> io::Result<Vec<Link>> {
    let mut socket = Socket::new(NETLINK_ROUTE)?;
    socket.bind_auto()?;
    let mut links = Vec::new();
    let ask = RouteNetlinkMessage::GetLink(LinkMessage::default());
    dump(&socket, ask, |answer| {
        if let RouteNetlinkMessage::NewLink(link) = answer {
            links.push(link_of(link));
        }
    })?;
    let ask = RouteNetlinkMessage::GetAddress(AddressMessage::default());
    dump(&socket, ask, |answer| {
        if let RouteNetlinkMessage::NewAddress(address) = answer
            && let Some(own) = own_address(&address)
            && let Some(link) = links.iter_mut().find(|l| l.index == address.header.index)
        {
            link.addresses.push(own);
        }
    })?;
    Ok(links)
}

fn link_of(message: LinkMessage) -> Link {
    let mut link = Link {
        index: message.header.index,
        name: String::new(),
        kind: None,
        link_type: message.header.link_layer_type.into(),
        up: message.header.flags.contains(LinkFlags::Up),
        addresses: Vec::new(),
    };
    for attribute in message.attributes {
        match attribute {
            LinkAttribute::IfName(name) => link.name = name,
            LinkAttribute::LinkInfo(info) => {
                link.kind = info.into_iter().find_map(|i| match i {
                    LinkInfo::Kind(kind) => Some(kind.to_string()),
                    _ => None,
                });
            }
            _ => {}
        }
    }
    link
}

/// With another end named, `Address` is that end and `Local` is ours.
fn own_address(message: &AddressMessage) -> Option<IpAddr> {
    let mut other = None;
    for attribute in &message.attributes {
        match attribute {
            AddressAttribute::Local(address) => return Some(*address),
            AddressAttribute::Address(address) => other = Some(*address),
            _ => {}
        }
    }
    other
}

fn send(socket: &Socket, message: RouteNetlinkMessage, flags: u16) -> io::Result<()> {
    let mut message = NetlinkMessage::from(message);
    message.header.flags = flags;
    message.finalize();
    let mut bytes = vec![0; message.buffer_len()];
    message.serialize(&mut bytes);
    // Port 0 is the kernel.
    socket.send_to(&bytes, &SocketAddr::new(0, 0), 0)?;
    Ok(())
}

/// Ask for a whole list and give each entry to `take`. Anything unexpected is
/// an error: half a list could hide one of our own addresses.
fn dump(
    socket: &Socket,
    ask: RouteNetlinkMessage,
    mut take: impl FnMut(RouteNetlinkMessage),
) -> io::Result<()> {
    send(socket, ask, NLM_F_REQUEST | NLM_F_DUMP)?;
    let mut changed = false;
    loop {
        let (bytes, from) = socket.recv_from_full()?;
        if from.port_number() != 0 {
            continue;
        }
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let message = NetlinkMessage::<RouteNetlinkMessage>::deserialize(rest)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            changed |= message.header.flags & NLM_F_DUMP_INTR != 0;
            let length = (message.header.length as usize).next_multiple_of(4);
            if length == 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            rest = rest.get(length..).unwrap_or_default();
            match message.payload {
                NetlinkPayload::InnerMessage(answer) => take(answer),
                NetlinkPayload::Done(_) if changed => {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                NetlinkPayload::Done(done) if done.code == 0 => return Ok(()),
                NetlinkPayload::Noop => {}
                _ => return Err(io::Error::other("the kernel gave no list of devices")),
            }
        }
    }
}

fn is_vpn(link: &Link) -> bool {
    link.up
        && link.link_type == ARPHRD_NONE
        && link.kind.as_deref().is_some_and(|k| VPN_KINDS.contains(&k))
}

/// An address no public network carries: the private IPv4 ranges, the one
/// carriers and Tailscale share (100.64.0.0/10) and IPv6's fc00::/7.
fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_private() || in_shared_range(address),
        IpAddr::V6(a) => a.is_unique_local(),
    }
}

/// 100.64.0.0/10.
fn in_shared_range(address: IpAddr) -> bool {
    matches!(address, IpAddr::V4(a) if a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64)
}

/// In a range Tailscale gives out. Only looked at on a tunnel: a phone network
/// uses the IPv4 one too.
fn is_tailscale(address: IpAddr) -> bool {
    in_shared_range(address)
        || matches!(address, IpAddr::V6(a) if a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0])
}

/// The address to use on a VPN's device: Tailscale's before another, and IPv4,
/// which is easier to type, before IPv6.
fn best(link: &Link) -> Option<IpAddr> {
    link.addresses
        .iter()
        .map(|a| a.to_canonical())
        .filter(|a| is_private(*a))
        .min_by_key(|a| (!is_tailscale(*a), a.is_ipv6()))
}

/// The VPN to listen on. `wanted` is the device the person picked: when it is
/// gone, or no VPN any more, no other one takes its place.
pub fn pick(links: &[Link], wanted: Option<&str>) -> Pick {
    let vpns: Vec<(u32, Found)> = links
        .iter()
        .filter(|link| is_vpn(link))
        .filter_map(|link| {
            let found = Found {
                device: link.name.clone(),
                address: best(link)?,
            };
            Some((link.index, found))
        })
        .collect();
    let meant = |(_, found): &&(u32, Found)| match wanted {
        Some(name) => found.device == name,
        None => is_tailscale(found.address),
    };
    let mut meant = vpns.iter().filter(meant);
    match (meant.next(), meant.next()) {
        (Some((index, found)), None) => Pick::Use {
            index: *index,
            device: found.device.clone(),
            address: found.address,
        },
        _ if wanted.is_some() || vpns.is_empty() => Pick::None,
        _ => Pick::Choose(vpns.into_iter().map(|(_, found)| found).collect()),
    }
}

/// Whether a caller at `from` may be heard: a private address that is not one
/// of `own`, this computer's. Calls from this computer itself are how a public
/// forwarder, such as Tailscale Funnel, would arrive.
pub fn may_call(from: IpAddr, own: &[IpAddr]) -> bool {
    let from = from.to_canonical();
    is_private(from) && !own.iter().any(|a| a.to_canonical() == from)
}

/// Tells when to look at the devices again.
pub struct Changes {
    socket: TokioSocket,
    due: Deadline,
}

impl Changes {
    /// Only inside a tokio runtime with IO and time.
    pub fn open() -> io::Result<Changes> {
        let mut socket = TokioSocket::new(NETLINK_ROUTE)?;
        socket.socket_mut().bind_auto()?;
        for group in GROUPS {
            socket.socket_ref().add_membership(group)?;
        }
        Ok(Changes {
            socket,
            due: Deadline::now() + LOOK_AGAIN,
        })
    }

    /// Returns when a link or an address has changed, or 5 s after it last
    /// returned. A wait broken off, as by `select!`, loses nothing.
    pub async fn next(&mut self) {
        let news = poll_fn(|cx| self.socket.poll_recv_from_full(cx));
        if let Ok(mut news) = timeout_at(self.due, news).await {
            // What changed doesn't matter: all of it is read again, so take
            // all that waits.
            let mut left = MOST_AT_ONCE;
            while left > 0 && !matches!(&news, Err(e) if !lost_some(e)) {
                news = self.socket.socket_ref().recv_from_full();
                left -= 1;
            }
            if news.is_err_and(|e| e.kind() != io::ErrorKind::WouldBlock) {
                // Never a busy loop.
                sleep(Duration::from_secs(1)).await;
            }
        }
        self.due = Deadline::now() + LOOK_AGAIN;
    }
}

/// The kernel had more to say than there was room for: that is a change too.
fn lost_some(error: &io::Error) -> bool {
    error.raw_os_error() == Some(Errno::NOBUFS.raw_os_error())
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::Command;
    use std::time::Instant;

    use netlink_packet_core::NLM_F_ACK;

    use super::*;

    const NONE: u16 = 65534;
    const ETHER: u16 = 1;
    const PPP: u16 = 512;

    fn link(
        index: u32,
        name: &str,
        kind: Option<&str>,
        link_type: u16,
        addresses: &[&str],
    ) -> Link {
        Link {
            index,
            name: name.to_string(),
            kind: kind.map(str::to_string),
            link_type,
            up: true,
            addresses: addresses.iter().map(|a| ip(a)).collect(),
        }
    }

    fn tun(index: u32, name: &str, addresses: &[&str]) -> Link {
        link(index, name, Some("tun"), NONE, addresses)
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn found(device: &str, address: &str) -> Found {
        Found {
            device: device.to_string(),
            address: ip(address),
        }
    }

    fn used(index: u32, device: &str, address: &str) -> Pick {
        Pick::Use {
            index,
            device: device.to_string(),
            address: ip(address),
        }
    }

    fn wifi() -> Link {
        link(2, "wlan0", None, ETHER, &["192.168.1.20", "fd00::20"])
    }

    #[test]
    fn tailscale_is_picked_by_itself() {
        let ts = tun(7, "tailscale0", &["fe80::1", "100.101.2.3"]);
        let other = tun(8, "tun0", &["10.8.0.2"]);
        let links = [wifi(), other.clone(), ts];
        assert_eq!(pick(&links, None), used(7, "tailscale0", "100.101.2.3"));

        let alone = [wifi(), tun(7, "ts", &["fd7a:115c:a1e0::5"])];
        assert_eq!(pick(&alone, None), used(7, "ts", "fd7a:115c:a1e0::5"));

        // IPv4 first, and Tailscale's own address before another on it.
        let both = [tun(
            7,
            "ts",
            &["fd7a:115c:a1e0::5", "10.1.1.1", "100.64.0.9"],
        )];
        assert_eq!(pick(&both, None), used(7, "ts", "100.64.0.9"));

        // The person's own pick counts over Tailscale.
        assert_eq!(pick(&links, Some("tun0")), used(8, "tun0", "10.8.0.2"));

        // Two of them: which one can't be told.
        let two = [tun(7, "a", &["100.101.2.3"]), tun(9, "b", &["100.99.0.1"])];
        let choice = vec![found("a", "100.101.2.3"), found("b", "100.99.0.1")];
        assert_eq!(pick(&two, None), Pick::Choose(choice));
    }

    #[test]
    fn wireguard_and_openvpn_wait_for_a_choice() {
        for kind in ["wireguard", "tun", "ovpn"] {
            let links = [wifi(), link(4, "wg0", Some(kind), NONE, &["10.8.0.2"])];
            let choice = Pick::Choose(vec![found("wg0", "10.8.0.2")]);
            assert_eq!(pick(&links, None), choice, "{kind}");
            assert_eq!(pick(&links, Some("wg0")), used(4, "wg0", "10.8.0.2"));
        }
        for address in [
            "172.16.0.1",
            "172.31.255.1",
            "192.168.7.1",
            "fc00::1",
            "fdff::1",
        ] {
            let links = [tun(4, "wg0", &[address])];
            assert_eq!(pick(&links, Some("wg0")), used(4, "wg0", address));
        }
        // An IPv4 address written as IPv6 is read as what it is.
        let links = [tun(4, "wg0", &["::ffff:10.8.0.2"])];
        assert_eq!(pick(&links, Some("wg0")), used(4, "wg0", "10.8.0.2"));
    }

    #[test]
    fn wifi_wired_tap_bridge_and_ppp_are_refused() {
        for name in ["wlan0", "tun0", "tailscale0", "wg0"] {
            for (kind, link_type) in [
                (None, ETHER),
                (Some("tun"), ETHER), // tap
                (Some("bridge"), ETHER),
                (Some("veth"), ETHER),
                (None, PPP),
                (Some("ppp"), PPP),
                (None, NONE),
                (Some("vxlan"), NONE),
            ] {
                let links = [link(3, name, kind, link_type, &["100.101.2.3", "10.0.0.2"])];
                assert_eq!(pick(&links, None), Pick::None, "{name} {kind:?}");
                assert_eq!(pick(&links, Some(name)), Pick::None, "{name} {kind:?}");
            }
        }
        let mut down = tun(3, "tailscale0", &["100.101.2.3"]);
        down.up = false;
        assert_eq!(pick(&[down], None), Pick::None);
    }

    #[test]
    fn carrier_nat_off_a_tunnel_is_refused() {
        for links in [
            [link(3, "wwan0", None, NONE, &["100.70.1.2"])],
            [link(3, "wwan0", Some("wwan"), NONE, &["100.70.1.2"])],
            [link(3, "eth0", None, ETHER, &["100.70.1.2"])],
        ] {
            assert_eq!(pick(&links, None), Pick::None);
            assert_eq!(pick(&links, Some(&links[0].name)), Pick::None);
        }
    }

    #[test]
    fn public_and_loopback_addresses_on_a_tunnel_are_refused() {
        for address in [
            "8.8.8.8",
            "127.0.0.1",
            "0.0.0.0",
            "169.254.1.1",
            "192.0.0.4", // clat
            "100.63.255.255",
            "100.128.0.1",
            "172.32.0.1",
            "::1",
            "::",
            "fe80::1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            let links = [tun(3, "tun0", &[address])];
            assert_eq!(pick(&links, None), Pick::None, "{address}");
            assert_eq!(pick(&links, Some("tun0")), Pick::None, "{address}");
        }
    }

    #[test]
    fn a_chosen_device_that_is_gone_is_not_replaced() {
        let ts = tun(7, "tailscale0", &["100.101.2.3"]);
        assert_eq!(pick(std::slice::from_ref(&ts), Some("wg0")), Pick::None);
        // Still there, but no VPN any more.
        let tap = link(8, "wg0", Some("tun"), ETHER, &["10.8.0.2"]);
        assert_eq!(pick(&[ts, tap], Some("wg0")), Pick::None);
    }

    #[test]
    fn callers_public_loopback_or_our_own_are_refused() {
        let own = [
            ip("100.101.2.3"),
            ip("192.168.1.20"),
            ip("fd7a:115c:a1e0::5"),
        ];
        for from in [
            "100.101.2.4",
            "10.8.0.3",
            "192.168.1.21",
            "fd7a:115c:a1e0::6",
        ] {
            assert!(may_call(ip(from), &own), "{from}");
        }
        assert!(may_call(ip("::ffff:100.101.2.4"), &own));
        for from in [
            "8.8.8.8",
            "::ffff:8.8.8.8",
            "127.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "fe80::1",
            "2001:db8::1",
            "100.101.2.3",
            "::ffff:100.101.2.3",
            "192.168.1.20",
            "fd7a:115c:a1e0::5",
        ] {
            assert!(!may_call(ip(from), &own), "{from}");
        }
        let mapped = [ip("::ffff:10.0.0.1")];
        assert!(!may_call(ip("10.0.0.1"), &mapped));
    }

    /// Makes the devices of the test below, in the namespace it runs in, and
    /// keeps them while the test program runs.
    const DEVICES: &str = r#"
import fcntl, os, socket, struct, sys

def request(sock, number, data):
    return fcntl.ioctl(sock, number, data)

def address(value):
    return struct.pack("H2x4s8x", socket.AF_INET, socket.inet_aton(value))

v4 = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)

def device(name, tap, own, peer=None):
    fd = os.open("/dev/net/tun", os.O_RDWR)
    flags = (2 if tap else 1) | 0x1000
    fcntl.ioctl(fd, 0x400454CA, struct.pack("16sH22x", name, flags))
    os.set_inheritable(fd, True)
    request(v4, 0x8916, struct.pack("16s16s", name, address(own)))
    if peer:
        request(v4, 0x8918, struct.pack("16s16s", name, address(peer)))
    up = struct.unpack("16sH14x", request(v4, 0x8913, struct.pack("16sH14x", name, 0)))[1]
    request(v4, 0x8914, struct.pack("16sH14x", name, up | 1))

device(b"ts0", False, "100.64.0.2", peer="100.64.0.1")
if os.path.exists("/proc/net/if_inet6"):
    v6 = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
    own = socket.inet_pton(socket.AF_INET6, "fd7a:115c:a1e0::2")
    index = socket.if_nametoindex("ts0")
    request(v6, 0x8916, struct.pack("16sIi", own, 64, index))
device(b"tun0", False, "10.8.0.2")
device(b"tap0", True, "100.64.9.2")
os.execv(sys.argv[1], sys.argv[1:])
"#;

    const IN_NAMESPACE: &str = "DHRUVA_TEST_IN_NAMESPACE";

    /// The real kernel's devices. Needs root and `/dev/net/tun`, so it makes
    /// a namespace of its own and runs only when asked.
    #[test]
    fn the_kernels_devices_are_read() {
        if std::env::var_os(IN_NAMESPACE).is_some() {
            return in_namespace();
        }
        if std::env::var("DHRUVA_TEST_NETNS").as_deref() != Ok("1") {
            // Not `eprintln!`: the test runner would keep that to itself.
            let _ = writeln!(
                io::stderr(),
                "SKIPPED the_kernels_devices_are_read: set DHRUVA_TEST_NETNS=1 and run as root."
            );
            return;
        }
        let status = Command::new("unshare")
            .args(["--net", "--", "python3", "-I", "-c", DEVICES])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "net::tests::the_kernels_devices_are_read"])
            .args(["--nocapture", "--test-threads=1"])
            .env(IN_NAMESPACE, "1")
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
    }

    fn in_namespace() {
        let all = links().unwrap();
        let named = |name: &str| all.iter().find(|l| l.name == name).unwrap();
        let ts = named("ts0");
        assert_eq!(
            (ts.kind.as_deref(), ts.link_type, ts.up),
            (Some("tun"), NONE, true)
        );
        // Its own addresses, not the other end's.
        assert!(ts.addresses.contains(&ip("100.64.0.2")), "{ts:?}");
        if std::path::Path::new("/proc/net/if_inet6").exists() {
            assert!(ts.addresses.contains(&ip("fd7a:115c:a1e0::2")), "{ts:?}");
        } else {
            let _ = writeln!(
                io::stderr(),
                "SKIPPED the IPv6 check: this kernel has none."
            );
        }
        assert!(!ts.addresses.contains(&ip("100.64.0.1")), "{ts:?}");
        let tap = named("tap0");
        assert_eq!((tap.kind.as_deref(), tap.link_type), (Some("tun"), ETHER));
        assert_eq!(pick(&all, None), used(ts.index, "ts0", "100.64.0.2"));
        assert_eq!(
            pick(&all, Some("tun0")),
            used(named("tun0").index, "tun0", "10.8.0.2")
        );
        assert_eq!(pick(&all, Some("tap0")), Pick::None);
        assert_eq!(pick(&all, Some("lo")), Pick::None);

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut changes = Changes::open().unwrap();
            // With nothing happening: after 5 s, also when the wait is
            // broken off and begun again, as in a `select!`.
            let start = Instant::now();
            while tokio::time::timeout(Duration::from_millis(250), changes.next())
                .await
                .is_err()
            {
                assert!(start.elapsed() < Duration::from_secs(8));
            }
            assert!(start.elapsed() >= Duration::from_millis(4500), "{start:?}");

            let start = Instant::now();
            take_down(named("ts0").index);
            changes.next().await;
            assert!(start.elapsed() < Duration::from_secs(1), "{start:?}");
            let after = links().unwrap();
            assert_eq!(pick(&after, Some("ts0")), Pick::None);
        });
    }

    fn take_down(index: u32) {
        let mut message = LinkMessage::default();
        message.header.index = index;
        message.header.change_mask = LinkFlags::Up;
        let mut socket = Socket::new(NETLINK_ROUTE).unwrap();
        socket.bind_auto().unwrap();
        let flags = NLM_F_REQUEST | NLM_F_ACK;
        send(&socket, RouteNetlinkMessage::SetLink(message), flags).unwrap();
    }
}
