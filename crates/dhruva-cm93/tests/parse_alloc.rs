// SPDX-License-Identifier: GPL-3.0-or-later

//! A header that claims far more than the file holds must be refused
//! without allocating for the claim. Alone in this binary (one test): it
//! swaps the global allocator.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;

use counting_alloc::{Counting, peak_during};
use dhruva_cm93::{Cm93Error, parse};

#[global_allocator]
static A: Counting = Counting;

/// A decoded cell: prolog, a header with the given fields, then `tail`.
/// `fields`: (offset in header, bytes).
fn cell(fields: &[(usize, &[u8])], tail: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 128];
    for (at, b) in fields {
        header[*at..*at + b.len()].copy_from_slice(b);
    }
    let mut v = Vec::new();
    v.extend_from_slice(&138u16.to_le_bytes());
    v.extend_from_slice(&(tail.len() as i32).to_le_bytes());
    v.extend_from_slice(&0i32.to_le_bytes());
    v.extend_from_slice(&header);
    v.extend_from_slice(tail);
    v
}

#[test]
fn header_claims_65535_records_in_100_bytes() {
    let max = 65535u16.to_le_bytes();
    let hundred = [0u8; 100];
    // Edges @64, 3-D records @78, 2-D points @88, features @94.
    let mut cases = vec![
        cell(&[(64, &max)], &hundred),
        cell(&[(78, &max)], &hundred),
        cell(&[(88, &max)], &hundred),
        cell(&[(94, &max)], &hundred),
        cell(&[(64, &max), (78, &max), (88, &max), (94, &max)], &hundred),
    ];
    // One edge that claims 65535 points; one 3-D record the same.
    let mut t = max.to_vec();
    t.extend_from_slice(&[0u8; 98]);
    cases.push(cell(&[(64, &1u16.to_le_bytes())], &t));
    cases.push(cell(&[(78, &1u16.to_le_bytes())], &t));
    // One feature whose area claims 65535 edge refs.
    let mut f = vec![30u8, 4];
    f.extend_from_slice(&200u16.to_le_bytes());
    f.extend_from_slice(&max);
    f.extend_from_slice(&[0u8; 90]);
    cases.push(cell(&[(94, &1u16.to_le_bytes())], &f));

    let (results, used) = peak_during(|| cases.iter().map(|c| parse(c)).collect::<Vec<_>>());
    for r in &results {
        assert!(matches!(r, Err(Cm93Error::Corrupt(_))), "{r:?}");
    }
    assert!(used < (1 << 20), "peak {used} bytes");
}
