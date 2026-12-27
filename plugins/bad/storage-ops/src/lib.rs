// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin that drives the `storage` and `files` interfaces.
//! `run-command("go")` takes `op` (text) and the arguments the op needs:
//! `name`, `to`, `data` (text), `offset`, `len`, `cap` and `chunk` (int).
//! It answers with one line of text, `ok`, `err <HostError>` or the result.
//!
//! Ops: `write`, `read`, `set-size`, `size`, `list`, `remove`, `rename`;
//! `fill` (write `chunk` bytes at a time into `name` until `cap` bytes or an
//! error: `bytes=N err=...`), `fill-files` (make files `f0`, `f1`, ... until
//! `cap` or an error: `files=N err=...`), `read-all` (read `name` through in
//! parts, never holding more than one: `total=N sum=S`); `pick` (ask the
//! person, keep the handle, read it through), `pick-read` (read the file
//! picked last through, by parts), `pick-drop` (drop the one picked last),
//! `picks` (how many are held).

use dhruva_plugin_sdk::prelude::*;
use std::cell::RefCell;

struct StorageOps;

thread_local! {
    static PICKED: RefCell<Vec<files::PickedFile>> = const { RefCell::new(Vec::new()) };
}

/// FNV-1a over what was read, so a test can tell the bytes arrived whole.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn err(e: HostError) -> String {
    format!("err {e:?}")
}

fn read_all(name: &str) -> String {
    let (mut off, mut sum) = (0u64, FNV_START);
    loop {
        match storage::read(name, off, 1 << 20) {
            Ok(b) if b.is_empty() => return format!("total={off} sum={sum:016x}"),
            Ok(b) => {
                sum = fnv(sum, &b);
                off += b.len() as u64;
            }
            Err(e) => return err(e),
        }
    }
}

fn pick_read_all(f: &files::PickedFile) -> String {
    let (mut off, mut sum) = (0u64, FNV_START);
    loop {
        match f.read(off, 4 << 20) {
            Ok(b) if b.is_empty() => {
                return format!(
                    "name={} size={} total={off} sum={sum:016x}",
                    f.name(),
                    f.size_bytes()
                );
            }
            Ok(b) => {
                sum = fnv(sum, &b);
                off += b.len() as u64;
            }
            Err(e) => return err(e),
        }
    }
}

fn run(args: &[Arg]) -> String {
    let text = |k: &str| {
        args.iter().find_map(|(n, v)| match v {
            Value::Text(t) if n == k => Some(t.clone()),
            _ => None,
        })
    };
    let int = |k: &str, d: i64| {
        args.iter()
            .find_map(|(n, v)| match v {
                Value::Int(i) if n == k => Some(*i),
                _ => None,
            })
            .unwrap_or(d)
    };
    let name = text("name").unwrap_or_else(|| "a".into());
    let op = text("op").unwrap_or_default();
    match op.as_str() {
        "write" => {
            let data = text("data").unwrap_or_default().into_bytes();
            match storage::write(&name, int("offset", 0) as u64, &data) {
                Ok(()) => "ok".into(),
                Err(e) => err(e),
            }
        }
        "read" => match storage::read(&name, int("offset", 0) as u64, int("len", 64) as u32) {
            Ok(b) => format!("{}:{}", b.len(), String::from_utf8_lossy(&b)),
            Err(e) => err(e),
        },
        "set-size" => match storage::set_size(&name, int("cap", 0) as u64) {
            Ok(()) => "ok".into(),
            Err(e) => err(e),
        },
        "size" => match storage::size(&name) {
            Ok(Some(n)) => format!("size={n}"),
            Ok(None) => "none".into(),
            Err(e) => err(e),
        },
        "list" => match storage::list() {
            Ok(v) => v
                .iter()
                .map(|f| format!("{}:{}", f.name, f.size_bytes))
                .collect::<Vec<_>>()
                .join(","),
            Err(e) => err(e),
        },
        "remove" => match storage::remove(&name) {
            Ok(()) => "ok".into(),
            Err(e) => err(e),
        },
        "rename" => match storage::rename(&name, &text("to").unwrap_or_default()) {
            Ok(()) => "ok".into(),
            Err(e) => err(e),
        },
        "fill" => {
            let chunk = int("chunk", 4096).clamp(1, 1 << 20) as usize;
            let cap = int("cap", 0).max(0) as u64;
            let buf = vec![0xAB; chunk];
            let mut done = 0u64;
            while done < cap {
                let n = (cap - done).min(chunk as u64) as usize;
                if let Err(e) = storage::write(&name, done, &buf[..n]) {
                    return format!("bytes={done} {}", err(e));
                }
                done += n as u64;
            }
            format!("bytes={done} err=none")
        }
        "fill-files" => {
            let cap = int("cap", 0).max(0) as u64;
            let mut n = 0u64;
            while n < cap {
                if let Err(e) = storage::write(&format!("f{n}"), 0, b"x") {
                    return format!("files={n} {}", err(e));
                }
                n += 1;
            }
            format!("files={n} err=none")
        }
        "read-all" => read_all(&name),
        "pick" => match files::pick_file("Pick", &[]) {
            Ok(Some(f)) => {
                let line = pick_read_all(&f);
                PICKED.with(|p| p.borrow_mut().push(f));
                line
            }
            Ok(None) => "cancelled".into(),
            Err(e) => err(e),
        },
        "pick-read" => PICKED.with(|p| match p.borrow().last() {
            Some(f) => pick_read_all(f),
            None => "no pick".into(),
        }),
        "pick-drop" => PICKED.with(|p| match p.borrow_mut().pop() {
            Some(_) => "ok".into(),
            None => "no pick".into(),
        }),
        "picks" => PICKED.with(|p| format!("picks={}", p.borrow().len())),
        _ => "unknown op".into(),
    }
}

impl Guest for StorageOps {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            commands: vec![
                CommandInfo {
                    name: "go".to_string(),
                    title: "Go".to_string(),
                    effect: EffectClass::Computes,
                    is_job: false,
                    takes_position: false,
                },
                CommandInfo {
                    name: "script".to_string(),
                    title: "Script".to_string(),
                    effect: EffectClass::Computes,
                    is_job: true,
                    takes_position: false,
                },
            ],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, args: Vec<Arg>) -> Result<Value, String> {
        if name != "go" {
            return Err("unknown command".to_string());
        }
        Ok(Value::Text(run(&args)))
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        let say = |step: &str, result: String| {
            log::log(&LogLine {
                level: LogLevel::Info,
                text: format!("script {name} {step} {result}"),
            });
        };
        let res = |r: Result<(), HostError>| match r {
            Ok(()) => "ok".to_string(),
            Err(e) => err(e),
        };
        match name.as_str() {
            "escapes" => {
                for bad in ["../x", "/abs", "a\\b", "a\0b", "a/../../b", ""] {
                    say(&format!("{bad:?}"), res(storage::write(bad, 0, b"x")));
                }
                say(
                    "read ..",
                    format!("{:?}", storage::read("../x", 0, 1).err()),
                );
                say("size /abs", format!("{:?}", storage::size("/abs").err()));
            }
            "roundtrip" => {
                say("write", res(storage::write("a.bin", 0, b"hello")));
                say("size", format!("{:?}", storage::size("a.bin")));
                say("read", format!("{:?}", storage::read("a.bin", 1, 100)));
                say("rename", res(storage::rename("a.bin", "b.bin")));
                say(
                    "list",
                    format!(
                        "{:?}",
                        storage::list().map(|v| v
                            .into_iter()
                            .map(|f| (f.name, f.size_bytes))
                            .collect::<Vec<_>>())
                    ),
                );
                say("remove", res(storage::remove("b.bin")));
                say("size-gone", format!("{:?}", storage::size("b.bin")));
            }
            "over-quota" => {
                let buf = vec![0xABu8; 16 * 1024];
                let mut done = 0u64;
                let mut last = "ok".to_string();
                while done < 4 << 20 {
                    match storage::write("big.bin", done, &buf) {
                        Ok(()) => done += buf.len() as u64,
                        Err(e) => {
                            last = err(e);
                            break;
                        }
                    }
                }
                say("fill", format!("written={done} {last}"));
                say("size", format!("{:?}", storage::size("big.bin")));
                say("small", res(storage::write("small.bin", 0, b"x")));
            }
            "read-big" => {
                // The perf test: two files read through with the SDK's
                // `StorageFile`, 1 MiB at a time (one part in memory).
                // Storage calls are not rate limited (the file pool bounds
                // them), so a read that took 200 ms or more was slow on its
                // own (a busy disk or a busy machine, or a `busy` that the
                // SDK waited out): `slow` counts those and `slow_us` is their
                // time. `read_us` is the time in the other reads, `total_us`
                // the whole pass (with the sum and the slow reads).
                use std::io::Read;
                for file in ["big20.bin", "big100.bin"] {
                    let line = match StorageFile::open(file) {
                        Err(e) => format!("err open {e}"),
                        Ok(mut f) => {
                            let mut buf = vec![0u8; 1 << 20];
                            let (mut off, mut sum) = (0u64, FNV_START);
                            let all = std::time::Instant::now();
                            let (mut read, mut slow_time, mut slow) =
                                (std::time::Duration::ZERO, std::time::Duration::ZERO, 0u32);
                            loop {
                                let t = std::time::Instant::now();
                                let got = f.read(&mut buf);
                                let took = t.elapsed();
                                if took >= std::time::Duration::from_millis(200) {
                                    slow_time += took;
                                    slow += 1;
                                } else {
                                    read += took;
                                }
                                match got {
                                    Ok(0) => {
                                        break format!(
                                            "total={off} sum={sum:016x} read_us={} slow={slow} slow_us={} total_us={}",
                                            read.as_micros(),
                                            slow_time.as_micros(),
                                            all.elapsed().as_micros()
                                        );
                                    }
                                    Ok(n) => {
                                        sum = fnv(sum, &buf[..n]);
                                        off += n as u64;
                                    }
                                    Err(e) => break format!("err read at {off}: {e}"),
                                }
                            }
                        }
                    };
                    say(file, line);
                }
            }
            "disk-full" => {
                say("first", res(storage::write("a.bin", 0, b"hello")));
                say("second", res(storage::write("a.bin", 0, b"again")));
                say("size", format!("{:?}", storage::size("a.bin")));
            }
            _ => say("unknown", String::new()),
        }
        say("end", String::new());
        Ok(Value::Text("done".into()))
    }
}

dhruva_plugin_sdk::export_plugin!(StorageOps);
