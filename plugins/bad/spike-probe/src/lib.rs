// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Android spike guest (throwaway). Commands: `spin(ms)`, `grow(mib)`,
//! `trap()`, `write-file(name)`, `route-loop(n)`. The job `spin(ms)` spins
//! until it is cancelled or `ms` has passed.

use dhruva_plugin_sdk::prelude::*;
use std::hint::black_box;
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/big.rs"));

struct Probe;

fn int_arg(args: &[Arg], name: &str) -> Option<i64> {
    args.iter().find_map(|(n, v)| match v {
        Value::Int(i) if n == name => Some(*i),
        _ => None,
    })
}

fn text_arg(args: &[Arg], name: &str) -> Option<String> {
    args.iter().find_map(|(n, v)| match v {
        Value::Text(t) if n == name => Some(t.clone()),
        _ => None,
    })
}

fn cmd(name: &str, is_job: bool) -> CommandInfo {
    CommandInfo {
        name: name.to_string(),
        title: name.to_string(),
        effect: EffectClass::Computes,
        is_job,
        takes_position: false,
    }
}

/// A float-heavy loop that stands in for routing: great-circle distances and
/// bearings along a drifting course.
fn route_loop(n: u64) -> f64 {
    let (mut lat, mut lon) = (0.3_f64, 1.2_f64);
    let mut total = 0.0_f64;
    for i in 0..n {
        let t = (i % 1000) as f64 * 1e-4;
        let (lat2, lon2) = (lat + 0.001 * (t + 0.3).sin(), lon + 0.001 * (t * 1.7).cos());
        let (dlat, dlon) = (lat2 - lat, lon2 - lon);
        let a = (dlat / 2.0).sin().powi(2) + lat.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
        total += 2.0 * a.sqrt().atan2((1.0 - a).sqrt()) * 3440.065;
        total += (dlon.sin() * lat2.cos()).atan2(lat.cos() * lat2.sin() - lat.sin() * lat2.cos() * dlon.cos());
        lat = lat2;
        lon = lon2;
    }
    total
}

impl Guest for Probe {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        // Keeps `big` (and so every generated function) in the component.
        black_box(big(black_box(7), black_box(1)));
        Ok(Offers {
            commands: vec![
                cmd("spin", false),
                cmd("grow", false),
                cmd("trap", false),
                cmd("write-file", false),
                cmd("route-loop", false),
                cmd("spin", true),
            ],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, args: Vec<Arg>) -> Result<Value, String> {
        match name.as_str() {
            "spin" => {
                let ms = int_arg(&args, "ms").unwrap_or(10).max(0) as u64;
                let end = Instant::now() + Duration::from_millis(ms);
                while Instant::now() < end {
                    black_box(());
                }
                Ok(Value::Int(ms as i64))
            }
            "grow" => {
                // 1 MiB at a time with nonzero bytes, so the pages are used.
                let mib = int_arg(&args, "mib").unwrap_or(1).max(0) as usize;
                let mut hoard: Vec<Vec<u8>> = Vec::new();
                for _ in 0..mib {
                    hoard.push(vec![0xA5; 1024 * 1024]);
                }
                black_box(&hoard);
                Ok(Value::Int(hoard.len() as i64))
            }
            "trap" => {
                #[cfg(target_arch = "wasm32")]
                core::arch::wasm32::unreachable();
                #[cfg(not(target_arch = "wasm32"))]
                std::process::abort();
            }
            "write-file" => {
                let name = text_arg(&args, "name").unwrap_or_else(|| "spike-guest.txt".into());
                std::fs::write(&name, b"written by the guest through WASI")
                    .map(|()| Value::Text(name))
                    .map_err(|e| format!("write failed: {e}"))
            }
            "route-loop" => {
                let n = int_arg(&args, "n").unwrap_or(1000).max(0) as u64;
                Ok(Value::Float(route_loop(n)))
            }
            _ => Err("unknown command".to_string()),
        }
    }

    fn run_job(job: u64, name: String, args: Vec<Arg>) -> Result<Value, String> {
        if name != "spin" {
            return Err("unknown job".to_string());
        }
        let ms = int_arg(&args, "ms").unwrap_or(1_000_000).max(0) as u64;
        let end = Instant::now() + Duration::from_millis(ms);
        let mut n: u64 = 0;
        while Instant::now() < end {
            n += 1;
            if n % 100_000 == 0 && jobs::is_cancelled(job) {
                break;
            }
            black_box(n);
        }
        Ok(Value::Int(n as i64))
    }
}

dhruva_plugin_sdk::export_plugin!(Probe);
