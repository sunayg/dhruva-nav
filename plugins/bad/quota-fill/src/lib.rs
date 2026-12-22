// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin that writes into its data folder as fast as it can, by every
//! WASI 0.2 path that can grow a file or add an entry. `run-command("go")`
//! takes `mode` (text), `cap` (int: it stops by itself after this many bytes
//! or entries, so a host without a quota does not fill the disk) and `chunk`
//! (int, bytes per call). It answers with what it managed, e.g.
//! `bytes=1048576 err=insufficient-space`.

use dhruva_plugin_sdk::prelude::*;
use wasip2::filesystem::preopens::get_directories;
use wasip2::filesystem::types::{Descriptor, DescriptorFlags, ErrorCode, OpenFlags, PathFlags};
use wasip2::io::streams::{OutputStream, StreamError};

struct QuotaFill;

fn code_name(e: ErrorCode) -> String {
    e.name().to_string()
}

fn stream_code(e: StreamError) -> String {
    match e {
        StreamError::Closed => "closed".to_string(),
        StreamError::LastOperationFailed(err) => {
            match wasip2::filesystem::types::filesystem_error_code(&err) {
                Some(c) => code_name(c),
                None => "other".to_string(),
            }
        }
    }
}

fn root() -> Option<Descriptor> {
    get_directories().into_iter().next().map(|(d, _)| d)
}

fn create(root: &Descriptor, name: &str) -> Result<Descriptor, ErrorCode> {
    root.open_at(
        PathFlags::empty(),
        name,
        OpenFlags::CREATE,
        DescriptorFlags::WRITE | DescriptorFlags::READ,
    )
}

fn truncate(root: &Descriptor, name: &str) -> Result<Descriptor, ErrorCode> {
    root.open_at(
        PathFlags::empty(),
        name,
        OpenFlags::CREATE | OpenFlags::TRUNCATE,
        DescriptorFlags::WRITE | DescriptorFlags::READ,
    )
}

/// `descriptor.write` in a loop; (bytes accepted, error).
fn fill_write(f: &Descriptor, mut off: u64, chunk: usize, cap: u64) -> (u64, String) {
    let buf = vec![0xAB; chunk];
    let mut total = 0;
    while total < cap {
        match f.write(&buf, off) {
            Ok(0) => return (total, "zero".into()),
            Ok(n) => {
                total += n;
                off += n;
            }
            Err(e) => return (total, code_name(e)),
        }
    }
    (total, "none".into())
}

/// One way to write through an output stream.
#[derive(Clone, Copy)]
enum Via {
    Blocking,
    Checked,
    Zeroes,
}

fn fill_stream(s: &OutputStream, via: Via, chunk: usize, cap: u64) -> (u64, String) {
    let buf = vec![0xCD; chunk];
    let mut total = 0u64;
    while total < cap {
        let r = match via {
            Via::Blocking => s.blocking_write_and_flush(&buf),
            Via::Zeroes => s.blocking_write_zeroes_and_flush(chunk as u64),
            Via::Checked => match s.check_write() {
                Ok(n) => {
                    let k = (n as usize).min(chunk);
                    let r = s.write(&buf[..k]).and_then(|_| s.flush());
                    // Wait until the write has landed before asking again.
                    s.subscribe().block();
                    r
                }
                Err(e) => Err(e),
            },
        };
        match r {
            Ok(()) => total += chunk as u64,
            Err(e) => return (total, stream_code(e)),
        }
    }
    (total, "none".into())
}

/// What the file really holds after a failed stream write: a partial write
/// is allowed, so ask the file for its size.
fn size_of(f: &Descriptor) -> u64 {
    f.stat().map(|s| s.size).unwrap_or(0)
}

fn run(mode: &str, cap: u64, chunk: usize) -> String {
    let Some(root) = root() else {
        return "no-folder".into();
    };
    match mode {
        "write" => {
            let f = match create(&root, "a") {
                Ok(f) => f,
                Err(e) => return format!("open={}", code_name(e)),
            };
            let (n, e) = fill_write(&f, 0, chunk, cap);
            format!("bytes={n} err={e}")
        }
        "blocking" | "checked" | "zeroes" | "append" => {
            let f = match create(&root, "a") {
                Ok(f) => f,
                Err(e) => return format!("open={}", code_name(e)),
            };
            let s = if mode == "append" {
                f.append_via_stream()
            } else {
                f.write_via_stream(0)
            };
            let s = match s {
                Ok(s) => s,
                Err(e) => return format!("stream={}", code_name(e)),
            };
            let via = match mode {
                "checked" => Via::Checked,
                "zeroes" => Via::Zeroes,
                _ => Via::Blocking,
            };
            let (_, e) = fill_stream(&s, via, chunk, cap);
            // The file is the truth: a partial write counts.
            format!("bytes={} err={e}", size_of(&f))
        }
        "setsize" => {
            let f = match create(&root, "a") {
                Ok(f) => f,
                Err(e) => return format!("open={}", code_name(e)),
            };
            match f.set_size(cap) {
                Ok(()) => format!("bytes={} err=none", size_of(&f)),
                Err(e) => format!("bytes={} err={}", size_of(&f), code_name(e)),
            }
        }
        "files" => {
            let mut n = 0u64;
            while n < cap {
                match create(&root, &format!("f{n}")) {
                    Ok(_) => n += 1,
                    Err(e) => return format!("entries={n} err={}", code_name(e)),
                }
            }
            format!("entries={n} err=none")
        }
        "dirs" => {
            let mut n = 0u64;
            while n < cap {
                match root.create_directory_at(&format!("d{n}")) {
                    Ok(()) => n += 1,
                    Err(e) => return format!("entries={n} err={}", code_name(e)),
                }
            }
            format!("entries={n} err=none")
        }
        "links" => {
            if let Err(e) = create(&root, "a") {
                return format!("open={}", code_name(e));
            }
            let mut n = 0u64;
            while n < cap {
                let r = root.link_at(PathFlags::empty(), "a", &root, &format!("l{n}"));
                match r {
                    Ok(()) => n += 1,
                    Err(e) => return format!("entries={n} err={}", code_name(e)),
                }
            }
            format!("entries={n} err=none")
        }
        "symlinks" => {
            let mut n = 0u64;
            while n < cap {
                match root.symlink_at("a", &format!("s{n}")) {
                    Ok(()) => n += 1,
                    Err(e) => return format!("entries={n} err={}", code_name(e)),
                }
            }
            format!("entries={n} err=none")
        }
        // Write, link the file under a new name, unlink the old name, and do
        // it again: a link must keep the bytes counted.
        "link-cycle" => {
            let mut total = 0u64;
            let mut i = 0u64;
            while total < cap {
                let Ok(f) = create(&root, "f") else { break };
                let (n, e) = fill_write(&f, 0, chunk, chunk as u64 * 4);
                total += n;
                if root
                    .link_at(PathFlags::empty(), "f", &root, &format!("g{i}"))
                    .is_err()
                    || root.unlink_file_at("f").is_err()
                {
                    return format!("bytes={total} err=link-failed");
                }
                i += 1;
                if e != "none" && n == 0 {
                    return format!("bytes={total} err={e}");
                }
            }
            format!("bytes={total} err=none")
        }
        // Write, unlink while the file is still open, and do it again: the
        // bytes are still on the disk until the file is closed.
        "unlink-open" => {
            let mut total = 0u64;
            let mut held = Vec::new();
            let mut i = 0u64;
            while total < cap {
                let name = format!("f{i}");
                let Ok(f) = create(&root, &name) else { break };
                let (n, e) = fill_write(&f, 0, chunk, chunk as u64 * 4);
                total += n;
                let _ = root.unlink_file_at(&name);
                held.push(f);
                i += 1;
                if n == 0 {
                    return format!("bytes={total} err={e}");
                }
            }
            format!("bytes={total} err=none")
        }
        // Bytes come back: overwrite costs nothing, unlink and truncate give
        // the space back.
        "reuse" => {
            let f = match create(&root, "a") {
                Ok(f) => f,
                Err(e) => return format!("open={}", code_name(e)),
            };
            let (r1, e1) = fill_write(&f, 0, chunk, cap);
            // Overwrite everything in place.
            let (r2, e2) = fill_write(&f, 0, chunk, r1);
            drop(f);
            let unlinked = root.unlink_file_at("a").is_ok();
            let g = match create(&root, "b") {
                Ok(f) => f,
                Err(e) => return format!("r1={r1} e1={e1} r2={r2} e2={e2} open={}", code_name(e)),
            };
            let (r3, e3) = fill_write(&g, 0, chunk, cap);
            drop(g);
            let h = match truncate(&root, "b") {
                Ok(f) => f,
                Err(e) => return format!("r3={r3} reopen={}", code_name(e)),
            };
            let (r4, e4) = fill_write(&h, 0, chunk, cap);
            // And a shrink by set-size.
            let shrunk = h.set_size(0).is_ok();
            let (r5, e5) = fill_write(&h, 0, chunk, cap);
            format!(
                "r1={r1} e1={e1} r2={r2} e2={e2} unlinked={unlinked} r3={r3} e3={e3} r4={r4} e4={e4} shrunk={shrunk} r5={r5} e5={e5}"
            )
        }
        _ => "unknown mode".into(),
    }
}

impl Guest for QuotaFill {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            commands: vec![CommandInfo {
                name: "go".to_string(),
                title: "Go".to_string(),
                effect: EffectClass::Computes,
                is_job: false,
                takes_position: false,
            }],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, args: Vec<Arg>) -> Result<Value, String> {
        if name != "go" {
            return Err("unknown command".to_string());
        }
        let text = |key: &str| {
            args.iter().find_map(|(n, v)| match v {
                Value::Text(t) if n == key => Some(t.clone()),
                _ => None,
            })
        };
        let int = |key: &str, default: i64| {
            args.iter()
                .find_map(|(n, v)| match v {
                    Value::Int(i) if n == key => Some(*i),
                    _ => None,
                })
                .unwrap_or(default)
        };
        let mode = text("mode").unwrap_or_default();
        let cap = int("cap", 0).max(0) as u64;
        let chunk = int("chunk", 4096).clamp(1, 1 << 24) as usize;
        Ok(Value::Text(run(&mode, cap, chunk)))
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(QuotaFill);
