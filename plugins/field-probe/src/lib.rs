// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Field probe: a test plugin that drives the `fields` interface through the
//! whole chain (guest, host, engine, field store).
//!
//! It offers one job, `script`; the name of the job picks what it does, and
//! every step says what happened in one log line:
//! `script <name> <step> <result>`.
//!
//! - `big`: publishes a wind field of 4.7 MB (4 hourly steps of 400 by 367
//!   points, u and v), lists the fields, samples one at half past the first
//!   step, reads the whole field back and a cut of it, and says whether
//!   every value came back equal (`read-back equal`, `cut equal`).
//! - `bad`: five fields that break a rule each (size mismatch, a NaN bound,
//!   longitude 200, times going backwards, 242 steps), each refused.
//! - `small:<dataset>`: publishes a tiny pressure field of that dataset.
//! - `list`: one line for each field the plugin may see.
//! - `sample:<id>`: samples a field at 35.5 N, 20.25 W, time 0.
//! - `read:<id>`: reads a field whole and says how many values came back.
//! - `remove:<id>`: removes a field.
//! - `show:<id>`: asks the app to draw a field, as numbers.

use dhruva_plugin_sdk::fields::{grid_from_fn, values_per_point};
use dhruva_plugin_sdk::prelude::*;

use fields::{Bbox, FieldLevel, FieldMeta, FieldQuantity, Grid};

const HOUR: i64 = 3_600_000;
const COLS: u32 = 400;
const ROWS: u32 = 367;
const STEPS: usize = 4;
const AREA: Bbox = Bbox {
    south_deg: 20.0,
    west_deg: -40.0,
    north_deg: 55.0,
    east_deg: -5.0,
};

/// The value of (step, component, row, column) of the big field.
fn big_value(step: usize, comp: usize, row: u32, col: u32) -> f32 {
    step as f32 * 1000.0 + comp as f32 * 500.0 + ((row * 7 + col * 3) % 251) as f32
}

fn meta(dataset: &str, q: FieldQuantity, steps: usize) -> FieldMeta {
    FieldMeta {
        dataset: dataset.to_string(),
        quantity: q,
        level: FieldLevel::HeightM(10.0),
        part: 0,
        run_time_ms: 0,
        valid_times_ms: (0..steps as i64).map(|i| i * HOUR).collect(),
        source: "field-probe".to_string(),
    }
}

fn big_grids() -> Vec<Grid> {
    (0..STEPS)
        .map(|s| {
            grid_from_fn(AREA, COLS, ROWS, FieldQuantity::WindMps, move |c, r, k| {
                big_value(s, c, r, k)
            })
        })
        .collect()
}

fn small_grid(v: f32) -> Grid {
    grid_from_fn(
        Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 1.0,
            east_deg: 1.0,
        },
        2,
        2,
        FieldQuantity::PressureMslPa,
        move |_, _, _| v,
    )
}

fn fnv(values: &[f32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in values {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

fn say(name: &str, step: &str, result: String) {
    log::log(&LogLine {
        level: LogLevel::Info,
        text: format!("script {name} {step} {result}"),
    });
}

fn at(lat: f64, lon: f64) -> LatLon {
    LatLon {
        lat_deg: lat,
        lon_deg: lon,
    }
}

/// Is the set of grids what `big_value` makes, cut to rows and columns?
fn check_big(
    set: &fields::GridSet,
    c0: u32,
    r0: u32,
    cols: u32,
    rows: u32,
    steps: &[usize],
) -> String {
    if set.valid_times_ms.len() != steps.len() || set.grids.len() != steps.len() {
        return format!("steps {} wanted {}", set.grids.len(), steps.len());
    }
    for (i, (g, &s)) in set.grids.iter().zip(steps).enumerate() {
        if set.valid_times_ms[i] != s as i64 * HOUR {
            return format!("time {i} is {}", set.valid_times_ms[i]);
        }
        if g.columns != cols || g.rows != rows {
            return format!("shape {}x{} wanted {cols}x{rows}", g.columns, g.rows);
        }
        let mut n = 0;
        for c in 0..values_per_point(FieldQuantity::WindMps) {
            for r in 0..rows {
                for k in 0..cols {
                    let want = big_value(s, c, r0 + r, c0 + k);
                    if g.values.get(n) != Some(&want) {
                        return format!("differs at step {s} value {n}");
                    }
                    n += 1;
                }
            }
        }
        if n != g.values.len() {
            return format!("{} values wanted {n}", g.values.len());
        }
    }
    "equal".to_string()
}

fn big(name: &str) {
    let m = meta("probe.big", FieldQuantity::WindMps, STEPS);
    let id = match fields::publish(&m, &big_grids()) {
        Ok(id) => id,
        Err(e) => {
            say(name, "publish", format!("err {e:?}"));
            return;
        }
    };
    say(name, "publish", format!("ok {id}"));
    match fields::list_fields() {
        Ok(v) => {
            let mine: Vec<String> = v
                .iter()
                .map(|f| format!("{}:{}:{}x{}", f.id, f.publisher, f.columns, f.rows))
                .collect();
            say(name, "list", format!("{mine:?}"));
        }
        Err(e) => say(name, "list", format!("err {e:?}")),
    }
    // Half past the first step, at a point between four columns.
    match fields::sample(std::slice::from_ref(&id), &[at(35.5, -20.25)], HOUR / 2) {
        Ok(v) => say(name, "sample", format!("{:?}", v)),
        Err(e) => say(name, "sample", format!("err {e:?}")),
    }
    // The whole field back.
    match fields::read_grid(&id, AREA, 0, (STEPS as i64 - 1) * HOUR) {
        Ok(set) => {
            let all: Vec<f32> = set
                .grids
                .iter()
                .flat_map(|g| g.values.iter().copied())
                .collect();
            say(
                name,
                "read-back",
                format!(
                    "{} total={} sum={:016x}",
                    check_big(&set, 0, 0, COLS, ROWS, &[0, 1, 2, 3]),
                    all.len(),
                    fnv(&all)
                ),
            );
        }
        Err(e) => say(name, "read-back", format!("err {e:?}")),
    }
    // A cut: columns 100 to 119 and rows 50 to 69 are 5 degrees...: ask for
    // the points inside a small box, which the engine widens by one point.
    let dx = (AREA.east_deg - AREA.west_deg) / f64::from(COLS - 1);
    let dy = (AREA.north_deg - AREA.south_deg) / f64::from(ROWS - 1);
    let (c0, c1, r0, r1) = (100u32, 119u32, 50u32, 69u32);
    let cut = Bbox {
        west_deg: AREA.west_deg + f64::from(c0) * dx + dx / 4.0,
        east_deg: AREA.west_deg + f64::from(c1) * dx - dx / 4.0,
        north_deg: AREA.north_deg - f64::from(r0) * dy - dy / 4.0,
        south_deg: AREA.north_deg - f64::from(r1) * dy + dy / 4.0,
    };
    match fields::read_grid(&id, cut, HOUR, 2 * HOUR) {
        Ok(set) => say(
            name,
            "cut",
            // Inside points are columns c0+1..=c1-1 (and rows likewise);
            // one more each side gives c0..=c1.
            check_big(&set, c0, r0, c1 - c0 + 1, r1 - r0 + 1, &[1, 2]),
        ),
        Err(e) => say(name, "cut", format!("err {e:?}")),
    }
}

fn bad(name: &str) {
    let m1 = |ds: &str| meta(ds, FieldQuantity::PressureMslPa, 1);
    let mut short = small_grid(1.0);
    short.values.pop();
    say(
        name,
        "size",
        format!("{:?}", fields::publish(&m1("b1"), &[short]).err()),
    );
    let mut nan = small_grid(1.0);
    nan.area.north_deg = f64::NAN;
    say(
        name,
        "nan",
        format!("{:?}", fields::publish(&m1("b2"), &[nan]).err()),
    );
    let mut lon = small_grid(1.0);
    lon.area.east_deg = 200.0;
    say(
        name,
        "lon",
        format!("{:?}", fields::publish(&m1("b3"), &[lon]).err()),
    );
    let mut back = meta("b4", FieldQuantity::PressureMslPa, 2);
    back.valid_times_ms = vec![HOUR, 0];
    say(
        name,
        "times",
        format!(
            "{:?}",
            fields::publish(&back, &[small_grid(1.0), small_grid(1.0)]).err()
        ),
    );
    let many: Vec<Grid> = (0..242).map(|_| small_grid(1.0)).collect();
    say(
        name,
        "steps",
        format!(
            "{:?}",
            fields::publish(&meta("b5", FieldQuantity::PressureMslPa, 242), &many).err()
        ),
    );
}

fn run(name: &str) {
    let (verb, arg) = match name.split_once(':') {
        Some((v, a)) => (v, a),
        None => (name, ""),
    };
    match verb {
        "big" => big(name),
        "bad" => bad(name),
        "small" => {
            let m = meta(arg, FieldQuantity::PressureMslPa, 1);
            say(
                name,
                "publish",
                format!("{:?}", fields::publish(&m, &[small_grid(7.0)])),
            );
        }
        "list" => match fields::list_fields() {
            Ok(v) => {
                say(name, "count", v.len().to_string());
                for f in v {
                    say(
                        name,
                        "field",
                        format!("{} {} {}", f.id, f.publisher, f.meta.dataset),
                    );
                }
            }
            Err(e) => say(name, "count", format!("err {e:?}")),
        },
        "sample" => say(
            name,
            "sample",
            format!(
                "{:?}",
                fields::sample(&[arg.to_string()], &[at(0.5, 0.5)], 0)
            ),
        ),
        "read" => say(
            name,
            "read",
            match fields::read_grid(
                arg,
                Bbox {
                    south_deg: 0.0,
                    west_deg: 0.0,
                    north_deg: 1.0,
                    east_deg: 1.0,
                },
                0,
                0,
            ) {
                Ok(s) => format!("ok grids={}", s.grids.len()),
                Err(e) => format!("err {e:?}"),
            },
        ),
        "remove" => say(name, "remove", format!("{:?}", fields::remove(arg))),
        "show" => {
            let list = [fields::FieldShow {
                field: arg.to_string(),
                look: fields::FieldLook::Numbers,
            }];
            say(name, "show", format!("{:?}", fields::show(&list)))
        }
        _ => say(name, "unknown", String::new()),
    }
}

struct FieldProbe;

impl Guest for FieldProbe {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            commands: vec![CommandInfo {
                name: "script".to_string(),
                title: "Script".to_string(),
                effect: EffectClass::Computes,
                is_job: true,
                takes_position: false,
            }],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown command {name}"))
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        run(&name);
        say(&name, "end", String::new());
        Ok(Value::Bool(true))
    }
}

dhruva_plugin_sdk::export_plugin!(FieldProbe);
