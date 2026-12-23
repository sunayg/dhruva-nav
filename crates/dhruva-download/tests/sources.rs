// SPDX-License-Identifier: GPL-3.0-or-later
use dhruva_download::sources::*;
use std::collections::HashMap;

fn list(version: u32, extra_url: &str) -> String {
    format!(
        r#"{{"schema":1,"list_version":{version},"sources":[{{
        "id":"s","name":"S","publisher":"P","home":"https://example.org/",
        "format":"kap","archive":"none","licence":"L","licence_url":"https://example.org/l",
        "keep":["*.kap"],"packs":[{{"id":"p","name":"P","url":"{extra_url}",
        "bytes":10,"unpacked_bytes":10}}]}}]}}"#
    )
}

#[test]
fn bundled_parses() {
    let l = bundled();
    assert_eq!(l.schema, SCHEMA);
    assert_eq!(l.list_version, 1);
    let mut regions: HashMap<String, Vec<(&str, Format)>> = HashMap::new();
    for s in &l.sources {
        for p in &s.packs {
            if let Some(r) = &p.region {
                regions
                    .entry(r.clone())
                    .or_default()
                    .push((&s.id, s.format));
            }
        }
    }
    // 24 regions on the servers on 2026-12-23 (26 files, less `test` and
    // the 2025 LakeConstance).
    assert!(regions.len() >= 24, "{}", regions.len());
    for (r, v) in &regions {
        assert!(v.contains(&("openseamap-kap", Format::Kap)), "{r}");
        assert!(v.contains(&("openseamap-mbtiles", Format::Mbtiles)), "{r}");
    }
    let noaa = l.sources.iter().find(|s| s.id == "noaa-enc").unwrap();
    assert!(noaa.official && !noaa.planning_only);
    assert!(noaa.packs.len() > 20);
    let g = l.sources.iter().find(|s| s.id == "gshhg").unwrap();
    assert_eq!(g.rename.len(), 5);
    assert_eq!(g.keep.len(), 20);
    let o = l
        .sources
        .iter()
        .find(|s| s.id == "open-waters-seamap")
        .unwrap();
    assert!(o.needs_reader && o.packs.is_empty());
    let bod = l
        .sources
        .iter()
        .flat_map(|s| &s.packs)
        .find(|p| p.id == "bodensee-kap")
        .unwrap();
    assert!(bod.bbox_approx);
}

#[test]
fn bundled_has_date_and_pack_kinds() {
    let l = bundled();
    assert_eq!(l.as_of.as_deref(), Some("2026-12-23"));
    let noaa = l.sources.iter().find(|s| s.id == "noaa-enc").unwrap();
    for p in &noaa.packs {
        let want = if p.id.starts_with("state-") {
            "state pack"
        } else {
            "district pack"
        };
        assert_eq!(p.kind.as_deref(), Some(want), "{}", p.id);
    }
    // A list without the new fields still parses.
    let old = parse(&list(1, "https://example.org/p.kap")).unwrap();
    assert_eq!(old.as_of, None);
    assert_eq!(old.sources[0].packs[0].kind, None);
}

#[test]
fn http_url_refused() {
    let e = parse(&list(1, "http://example.org/a.kap")).unwrap_err();
    assert!(e.to_string().contains("url"), "{e}");
}

#[test]
fn unknown_schema_refused() {
    let j = list(1, "https://example.org/a").replace(r#""schema":1"#, r#""schema":99"#);
    assert!(parse(&j).is_err());
}

#[test]
fn duplicate_id_refused() {
    let j = list(1, "https://example.org/a").replace(r#""id":"p""#, r#""id":"s""#);
    assert!(parse(&j).is_err());
}

#[test]
fn bad_id_and_ratio_refused() {
    let j = list(1, "https://example.org/a").replace(r#""id":"p""#, r#""id":"../p""#);
    assert!(parse(&j).is_err());
    let j = list(1, "https://example.org/a").replace(r#""keep""#, r#""max_ratio":500,"keep""#);
    assert!(parse(&j).is_err());
}

#[test]
fn bbox_crossing_180_allowed() {
    let j = list(1, "https://example.org/a").replace(
        r#""unpacked_bytes":10"#,
        r#""unpacked_bytes":10,"bbox_deg":[170,-20,-170,-10]"#,
    );
    let l = parse(&j).unwrap();
    assert_eq!(
        l.sources[0].packs[0].bbox_deg,
        Some([170.0, -20.0, -170.0, -10.0])
    );
    assert_eq!(l.sources[0].max_ratio, 10);
}

#[test]
fn newer_list_wins() {
    let d = tempfile::tempdir().unwrap();
    assert!(accept_newer(d.path(), &list(2, "https://example.org/a")).unwrap());
    assert_eq!(load(d.path()).list_version, 2);
    assert!(d.path().join(SAVED_NAME).exists());
}

#[test]
fn older_list_ignored() {
    let d = tempfile::tempdir().unwrap();
    assert!(!accept_newer(d.path(), &list(1, "https://example.org/a")).unwrap());
    assert!(!d.path().join(SAVED_NAME).exists());
    assert_eq!(load(d.path()).list_version, 1);
}

#[test]
fn broken_newer_list_ignored() {
    let d = tempfile::tempdir().unwrap();
    assert!(accept_newer(d.path(), "{ not json").is_err());
    assert!(accept_newer(d.path(), &list(5, "http://example.org/a")).is_err());
    assert!(!d.path().join(SAVED_NAME).exists());
    assert_eq!(load(d.path()).list_version, 1);
    // A corrupt saved copy falls back to the bundled list.
    std::fs::write(d.path().join(SAVED_NAME), "garbage").unwrap();
    assert_eq!(load(d.path()).list_version, 1);
}
