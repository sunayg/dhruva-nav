// SPDX-License-Identifier: GPL-3.0-or-later

//! The queue between the supervisor and a host's writer thread.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::sync::{Condvar, Mutex};

use dhruva_plugin_protocol::{Call, Event, FdIndex, Reply, ToHost};

use super::lock;

/// Most messages waiting (spec §6.7).
pub const OUTBOX_MESSAGES: usize = 256;
/// Most bytes of payload waiting (a `Load` carries a whole component).
pub const OUTBOX_BYTES: usize = 128 * 1024 * 1024;

/// The queue is full and nothing in it can be dropped (or it is closed).
#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

/// Every file handle a message refers to (by [`FdIndex`]) is among the
/// `fds` that go with it. The protocol does not check this: a message that
/// names handle 3 of 1 would make the host fail or, worse, take a handle
/// that belongs to another message. The engine checks it on its send path;
/// no message from a host can carry a handle (host frames are read with
/// none allowed).
pub fn fd_indices_ok(m: &ToHost, fds: usize) -> bool {
    let ok = |i: &FdIndex| usize::from(i.0) < fds;
    match m {
        ToHost::Load { data_dir, .. } => data_dir.as_ref().is_none_or(ok),
        ToHost::Reply {
            result: Ok(Reply::File(i)),
            ..
        } => ok(i),
        _ => true,
    }
}

/// Which messages replace an older one for the same plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    plugin: String,
    kind: u8,
}

fn key(m: &ToHost) -> Option<Key> {
    let ToHost::Call {
        plugin,
        call: Call::Event(ev),
        ..
    } = m
    else {
        return None;
    };
    let kind = match ev {
        Event::Fix(_) => 0,
        Event::ActiveRoute(_) => 1,
        Event::ColourMode(_) => 2,
        Event::Follow(_) => 3,
        _ => return None,
    };
    Some(Key {
        plugin: plugin.0.clone(),
        kind,
    })
}

/// What a reply holds, roughly: its collections and text.
fn reply_size(r: &Reply) -> usize {
    const POINT: usize = 16;
    match r {
        Reply::Fetched { body, headers, .. } => body.len() + headers.len() * 64,
        Reply::Routes(v) => v.iter().map(|x| 64 + x.id.len() + x.name.len()).sum(),
        Reply::Route(Some(r)) => r.name.len() + r.points.len() * POINT,
        Reply::Marks(v) => v.iter().map(|x| 64 + x.id.len() + x.name.len()).sum(),
        Reply::Mark(Some(x)) => 64 + x.id.len() + x.name.len(),
        Reply::Tracks { items, .. } => items.iter().map(|x| 64 + x.id.len() + x.name.len()).sum(),
        Reply::Track(t) => t.name.len() + t.points.len() * (POINT + 8),
        Reply::Active { route, points, .. } => {
            route.as_ref().map_or(0, |r| r.id.len() + r.name.len()) + points.len() * POINT + 128
        }
        _ => 0,
    }
}

/// What a message costs in memory, roughly: its payload.
fn size(m: &ToHost) -> usize {
    match m {
        ToHost::Load {
            wasm,
            compiled,
            settings_json,
            ..
        } => 64 + wasm.len() + compiled.as_ref().map_or(0, Vec::len) + settings_json.len(),
        ToHost::Reply { result: Ok(r), .. } => 64 + reply_size(r),
        _ => 64,
    }
}

#[derive(Default)]
struct State {
    q: VecDeque<(ToHost, usize, Vec<OwnedFd>)>,
    bytes: usize,
    closed: bool,
}

pub struct Outbox {
    s: Mutex<State>,
    cv: Condvar,
}

impl Default for Outbox {
    fn default() -> Self {
        Self::new()
    }
}

impl Outbox {
    pub fn new() -> Self {
        Outbox {
            s: Mutex::new(State::default()),
            cv: Condvar::new(),
        }
    }

    /// Never blocks. A new `Event::Fix`, `ActiveRoute`, `ColourMode` or
    /// `Follow` call replaces a waiting one for the same plugin; when the
    /// queue is full the oldest such call is dropped to make room, and if
    /// there is none the message is refused.
    pub fn push(&self, msg: ToHost) -> Result<(), Busy> {
        self.push_with_fds(msg, Vec::new())
    }

    /// Like [`push`](Self::push), with file handles that go out in the same
    /// frame. Refused (and the handles closed) if the message names a
    /// handle that is not in `fds`.
    pub fn push_with_fds(&self, msg: ToHost, fds: Vec<OwnedFd>) -> Result<(), Busy> {
        if !fd_indices_ok(&msg, fds.len()) {
            return Err(Busy);
        }
        let sz = size(&msg);
        let mut s = lock(&self.s);
        if s.closed {
            return Err(Busy);
        }
        let k = key(&msg);
        if let Some(k) = &k
            && let Some(slot) = s.q.iter().position(|(m, _, _)| key(m).as_ref() == Some(k))
        {
            // The new one goes to the back, in the order it was made.
            if let Some(old) = s.q.remove(slot) {
                s.bytes -= old.1;
            }
            s.bytes += sz;
            s.q.push_back((msg, sz, fds));
            self.cv.notify_one();
            return Ok(());
        }
        let full = |s: &State| {
            s.q.len() >= OUTBOX_MESSAGES || (!s.q.is_empty() && s.bytes + sz > OUTBOX_BYTES)
        };
        while full(&s) {
            let Some(i) = s.q.iter().position(|(m, _, _)| key(m).is_some()) else {
                return Err(Busy);
            };
            if let Some((_, old, _)) = s.q.remove(i) {
                s.bytes -= old;
            }
        }
        s.bytes += sz;
        s.q.push_back((msg, sz, fds));
        self.cv.notify_one();
        Ok(())
    }

    /// Wait for the next message. `None` once closed.
    #[cfg(test)]
    pub fn pop(&self) -> Option<ToHost> {
        self.pop_with_fds().map(|(m, _)| m)
    }

    /// Wait for the next message and the handles that go with it.
    pub fn pop_with_fds(&self) -> Option<(ToHost, Vec<OwnedFd>)> {
        let mut s = lock(&self.s);
        loop {
            if s.closed {
                return None;
            }
            if let Some((m, sz, fds)) = s.q.pop_front() {
                s.bytes -= sz;
                return Some((m, fds));
            }
            s = self.cv.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Refuse new messages, drop the queue and wake `pop`.
    pub fn close(&self) {
        let mut s = lock(&self.s);
        s.closed = true;
        s.q.clear();
        s.bytes = 0;
        self.cv.notify_all();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        lock(&self.s).q.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_plugin_protocol::{
        Call, CallId, ColourModeKind, Event, FixData, LatLon, Limits, PluginId,
    };

    fn fix() -> FixData {
        FixData {
            at: LatLon {
                lat_deg: 1.0,
                lon_deg: 2.0,
            },
            cog_deg: None,
            sog_kn: None,
            accuracy_m: None,
            utc_ms: 0,
            simulated: false,
        }
    }

    fn call(n: u64, plugin: &str, ev: Event) -> ToHost {
        ToHost::Call {
            id: CallId(n),
            plugin: PluginId(plugin.into()),
            call: Call::Event(ev),
        }
    }

    fn drain(o: &Outbox) -> Vec<ToHost> {
        let mut v = Vec::new();
        while o.len() > 0 {
            v.push(o.pop().unwrap());
        }
        v
    }

    #[test]
    fn an_fd_index_past_the_attached_handles_is_refused() {
        use dhruva_plugin_protocol::{FdIndex, HostError, Reply, ReqId};
        let load = |i: Option<u8>| ToHost::Load {
            plugin: PluginId("org.a".into()),
            wasm: vec![],
            compiled: None,
            limits: Limits {
                memory_bytes: 1,
                init_ms: 1,
                quick_ms: 1,
                storage_bytes: 0,
                storage_used_bytes: 0,
            },
            first_run: false,
            settings_json: "{}".into(),
            permissions: vec![],
            data_dir: i.map(FdIndex),
        };
        assert!(fd_indices_ok(&load(None), 0));
        assert!(fd_indices_ok(&load(Some(0)), 1));
        assert!(!fd_indices_ok(&load(Some(0)), 0));
        assert!(!fd_indices_ok(&load(Some(1)), 1));
        assert!(!fd_indices_ok(&load(Some(255)), 4));
        let file = |i: u8| ToHost::Reply {
            req: ReqId(1),
            result: Ok(Reply::File(FdIndex(i))),
        };
        assert!(fd_indices_ok(&file(0), 1));
        assert!(!fd_indices_ok(&file(1), 1));
        let err = ToHost::Reply {
            req: ReqId(1),
            result: Err(HostError::Busy),
        };
        assert!(fd_indices_ok(&err, 0));
    }

    #[test]
    fn keeps_order() {
        let o = Outbox::new();
        for n in 0..5 {
            o.push(ToHost::Ping { n }).unwrap();
        }
        let got: Vec<_> = drain(&o)
            .into_iter()
            .map(|m| match m {
                ToHost::Ping { n } => n,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(got, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_new_fix_replaces_a_waiting_one_for_the_same_plugin_only() {
        let o = Outbox::new();
        o.push(call(1, "a", Event::Fix(fix()))).unwrap();
        o.push(call(2, "b", Event::Fix(fix()))).unwrap();
        o.push(call(3, "a", Event::Fix(fix()))).unwrap();
        let ids: Vec<_> = drain(&o)
            .into_iter()
            .map(|m| match m {
                ToHost::Call { id, .. } => id.0,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(ids, [2, 3]);
    }

    #[test]
    fn active_route_and_colour_mode_coalesce_and_other_events_do_not() {
        let o = Outbox::new();
        o.push(call(1, "a", Event::ActiveRoute(None))).unwrap();
        o.push(call(2, "a", Event::ActiveRoute(Some("r".into()))))
            .unwrap();
        o.push(call(3, "a", Event::ColourMode(ColourModeKind::Day)))
            .unwrap();
        o.push(call(4, "a", Event::ColourMode(ColourModeKind::Night)))
            .unwrap();
        o.push(call(5, "a", Event::Paused)).unwrap();
        o.push(call(6, "a", Event::Paused)).unwrap();
        assert_eq!(o.len(), 4);
    }

    #[test]
    fn full_queue_refuses_with_busy_and_never_waits() {
        let o = Outbox::new();
        for n in 0..OUTBOX_MESSAGES as u64 {
            o.push(ToHost::Ping { n }).unwrap();
        }
        assert_eq!(o.push(ToHost::Ping { n: 999 }), Err(Busy));
        assert_eq!(o.len(), OUTBOX_MESSAGES);
    }

    #[test]
    fn full_queue_drops_the_oldest_coalescable_message_first() {
        let o = Outbox::new();
        o.push(call(1, "a", Event::Fix(fix()))).unwrap();
        for n in 1..OUTBOX_MESSAGES as u64 {
            o.push(ToHost::Ping { n }).unwrap();
        }
        o.push(ToHost::Ping { n: 999 }).unwrap();
        assert_eq!(o.len(), OUTBOX_MESSAGES);
        assert!(drain(&o).iter().all(|m| matches!(m, ToHost::Ping { .. })));
    }

    #[test]
    fn payload_bytes_are_bounded() {
        let o = Outbox::new();
        let load = |n: usize| ToHost::Load {
            plugin: PluginId("a".into()),
            wasm: vec![0; n],
            compiled: None,
            limits: Limits {
                memory_bytes: 1,
                init_ms: 1,
                quick_ms: 1,
                storage_bytes: 0,
                storage_used_bytes: 0,
            },
            first_run: false,
            settings_json: String::new(),
            permissions: vec![],
            data_dir: None,
        };
        o.push(load(100 << 20)).unwrap();
        assert_eq!(o.push(load(100 << 20)), Err(Busy));
        // Small messages still fit.
        o.push(ToHost::Ping { n: 1 }).unwrap();
    }

    #[test]
    fn closed_queue_refuses_and_pop_ends() {
        let o = Outbox::new();
        o.push(ToHost::Ping { n: 1 }).unwrap();
        o.close();
        assert_eq!(o.push(ToHost::Ping { n: 2 }), Err(Busy));
        assert!(o.pop().is_none());
    }

    #[test]
    fn pop_waits_for_a_push() {
        let o = std::sync::Arc::new(Outbox::new());
        let o2 = o.clone();
        let t = std::thread::spawn(move || o2.pop());
        std::thread::sleep(std::time::Duration::from_millis(30));
        o.push(ToHost::Ping { n: 7 }).unwrap();
        assert!(matches!(t.join().unwrap(), Some(ToHost::Ping { n: 7 })));
    }
}
