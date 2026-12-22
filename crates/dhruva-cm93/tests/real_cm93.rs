// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads a real CM93 set. Not run by default.
//!
//! `DHRUVA_TEST_CM93=<root> cargo test --release -p dhruva-cm93 \
//!  --test real_cm93 -- --ignored --nocapture`
//! `<root>` holds the eight-digit block folders and the dictionaries (or
//! the dictionaries sit in a folder above it). Nothing is copied or written.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dhruva_cm93::{Dictionary, Level, ReadContext, read_cell, read_cell_file};

/// Cells of the reference set that are known to be bad. Exactly these must
/// fail, no more and no fewer. Names are `<block>/<level>/<file>`, relative
/// to the root. A cell is listed only when OpenCPN rejects it too, so the
/// fault is in the file, not in our reader. If you test another set, add its
/// own known-bad cells here with the reason.
const KNOWN_BAD: &[(&str, &str)] = &[
    (
        "02700420/F/02870471.F",
        "bad cell file: OpenCPN rejects it too (PR #41)",
    ),
    (
        "03900060/E/03940087.E",
        "bad cell file: OpenCPN rejects it too (PR #41)",
    ),
];
/// The largest cell may not take longer than this to read and build.
const LIMIT: Duration = Duration::from_millis(100);
const RUNS: u32 = 10;

fn root() -> Option<PathBuf> {
    match std::env::var("DHRUVA_TEST_CM93") {
        Ok(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => {
            eprintln!("DHRUVA_TEST_CM93 is not set: skipped");
            None
        }
    }
}

fn dictionary(root: &Path) -> Dictionary {
    let stop = root.parent().unwrap_or(root);
    let dir = Dictionary::find(root, stop).expect("no CM93 dictionary at the root or above it");
    Dictionary::load(&dir).expect("dictionary loads")
}

struct Cell {
    path: PathBuf,
    rel: String,
    level: Level,
    index: u32,
    subcell: char,
}

fn is_block(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_digit())
}

/// `<sub><lat:3><lon:4>.<L>` with an optional `.xz`, any case.
fn parse_name(name: &str) -> Option<(char, u32)> {
    let stem = match name.len() {
        10 => name,
        13 if name[10..].eq_ignore_ascii_case(".xz") => &name[..10],
        _ => return None,
    };
    let b = stem.as_bytes();
    if !b[0].is_ascii_alphanumeric()
        || !b[1..8].iter().all(u8::is_ascii_digit)
        || b[8] != b'.'
        || Level::from_letter(b[9].to_ascii_uppercase() as char).is_none()
    {
        return None;
    }
    let lat: u32 = format!("0{}", &stem[1..4]).parse().ok()?;
    let lon: u32 = stem[4..8].parse().ok()?;
    Some((b[0].to_ascii_uppercase() as char, lat * 10_000 + lon))
}

/// Every cell file at `root/<block>/<level>/`. A nested copy of the set inside
/// a block folder is not a one-letter level folder, so it is not entered.
fn cells(root: &Path) -> Vec<Cell> {
    let mut out = Vec::new();
    let mut blocks: Vec<_> = std::fs::read_dir(root)
        .expect("read root")
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(is_block) && e.path().is_dir())
        .collect();
    blocks.sort_by_key(|e| e.file_name());
    for block in blocks {
        for l in std::fs::read_dir(block.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let ln = l.file_name().to_string_lossy().into_owned();
            let mut ch = ln.chars();
            let (Some(c), None) = (ch.next(), ch.next()) else {
                continue;
            };
            let Some(level) = Level::from_letter(c.to_ascii_uppercase()) else {
                continue;
            };
            if !l.path().is_dir() {
                continue;
            }
            for f in std::fs::read_dir(l.path()).into_iter().flatten().flatten() {
                let fname = f.file_name().to_string_lossy().into_owned();
                let Some((subcell, index)) = parse_name(&fname) else {
                    continue;
                };
                let rel = format!("{}/{ln}/{fname}", block.file_name().to_string_lossy());
                out.push(Cell {
                    path: f.path(),
                    rel,
                    level,
                    index,
                    subcell,
                });
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

fn open_cell(c: &Cell, dict: &Dictionary) -> Result<(), String> {
    let none = |_: &str| (0.0, 0.0);
    let r = catch_unwind(AssertUnwindSafe(|| {
        let bytes = read_cell_file(&c.path).map_err(|e| e.to_string())?;
        let ctx = ReadContext {
            dict,
            level: c.level,
            cell_index: c.index,
            subcell: c.subcell,
            set_id: "real",
            offsets: &none,
        };
        read_cell(&bytes, &ctx)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }));
    match r {
        Ok(r) => r,
        Err(_) => Err("PANIC".into()),
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn every_cell_opens() {
    let Some(root) = root() else { return };
    let dict = dictionary(&root);
    let all = cells(&root);
    assert!(!all.is_empty(), "no cell files under {}", root.display());
    let mut per_level: BTreeMap<char, (usize, usize)> = BTreeMap::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut panics = 0;
    for c in &all {
        let e = per_level.entry(c.level.letter()).or_default();
        e.0 += 1;
        if let Err(why) = open_cell(c, &dict) {
            e.1 += 1;
            if why == "PANIC" {
                panics += 1;
            }
            failed.push((c.rel.clone(), why));
        }
    }
    eprintln!("cells: {}", all.len());
    for (l, (n, bad)) in &per_level {
        eprintln!("level {l}: {n} cells, {bad} failed");
    }
    for (rel, why) in &failed {
        eprintln!("FAILED {rel}: {why}");
    }
    assert_eq!(panics, 0, "a cell read panicked");
    let unexpected: Vec<&str> = failed
        .iter()
        .map(|(rel, _)| rel.as_str())
        .filter(|rel| !KNOWN_BAD.iter().any(|(k, _)| k == rel))
        .collect();
    assert!(
        unexpected.is_empty(),
        "cells fail that are not known-bad: {unexpected:?}"
    );
    let now_good: Vec<&str> = KNOWN_BAD
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| all.iter().any(|c| c.rel == *k))
        .filter(|k| !failed.iter().any(|(rel, _)| rel == k))
        .collect();
    assert!(
        now_good.is_empty(),
        "known-bad cells now load (remove them from KNOWN_BAD): {now_good:?}"
    );
}

#[test]
#[ignore = "needs DHRUVA_TEST_CM93"]
fn largest_cell_time() {
    let Some(root) = root() else { return };
    let dict = dictionary(&root);
    let all = cells(&root);
    let big = all
        .iter()
        .max_by_key(|c| std::fs::metadata(&c.path).map(|m| m.len()).unwrap_or(0))
        .expect("a cell");
    let size = std::fs::metadata(&big.path).map(|m| m.len()).unwrap_or(0);
    eprintln!("largest cell file: {} ({size} bytes)", big.rel);
    let mut total = Duration::ZERO;
    let mut worst = Duration::ZERO;
    for run in 1..=RUNS {
        let t = Instant::now();
        open_cell(big, &dict).expect("the largest cell reads");
        let d = t.elapsed();
        eprintln!("run {run}: {d:?}");
        total += d;
        worst = worst.max(d);
    }
    let mean = total / RUNS;
    eprintln!("mean {mean:?}, slowest {worst:?}, limit {LIMIT:?}");
    assert!(
        mean <= LIMIT,
        "largest cell takes {mean:?} on average, over {LIMIT:?}: build .dpc for CM93 (design §3)"
    );
}
