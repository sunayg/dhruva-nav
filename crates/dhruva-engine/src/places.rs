// SPDX-License-Identifier: GPL-3.0-or-later
//! The offline list of places that "Search a place" finds.
//!
//! The list is made by `tools/places/places.py` (see its README): one place a
//! line, packed with zlib and built into the engine. It is unpacked on the
//! first search. No network.

use dhruva_core::{LatLon, distance_nm};
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

static DATA: &[u8] = include_bytes!("../data/places.tsv.z");

/// A longer query names no place.
const MAX_QUERY_BYTES: usize = 200;
/// The towns at the head of the file (the largest) that are listed with the
/// countries and waters, before smaller places.
const LARGE_TOWNS: usize = 1000;
/// With no comma, at most this many words are tried as "name, within".
const MAX_SPLIT_WORDS: usize = 10;

/// Other names people type for countries, by ISO code, split by `;`.
const COUNTRY_NAMES: &[(&str, &str)] = &[
    ("AE", "UAE"),
    ("GB", "UK;Britain;Great Britain"),
    ("NL", "Holland;Netherlands"),
    ("TR", "Turkey;Türkiye"),
    ("US", "USA;US;America"),
];

/// Latin letters with accents and the like, lower case, by their plain form.
const ACCENTS: &[(&str, &str)] = &[
    ("a", "àáâãäåāăąǎǟǡǻȁȃȧḁạảấầẩẫậắằẳẵặ"),
    ("ae", "æǣǽ"),
    ("b", "ḃḅḇ"),
    ("c", "çćĉċčḉ"),
    ("d", "ďḋḍḏḑḓđð"),
    ("dz", "ǆǳ"),
    ("e", "èéêëēĕėęěȅȇȩḕḗḙḛḝẹẻẽếềểễệəǝɛ"),
    ("f", "ḟƒ"),
    ("g", "ĝğġģǧǵḡɣ"),
    ("h", "ĥȟḣḥḧḩḫẖħ"),
    ("i", "ìíîïĩīĭįǐȉȋḭḯỉịı"),
    ("ij", "ĳ"),
    ("j", "ĵǰ"),
    ("k", "ķǩḱḳḵĸ"),
    ("l", "ĺļľḷḹḻḽł"),
    ("lj", "ǉ"),
    ("m", "ḿṁṃ"),
    ("n", "ñńņňǹṅṇṉṋ"),
    ("ng", "ŋ"),
    ("nj", "ǌ"),
    ("o", "òóôõöōŏőơǒǫǭȍȏȫȭȯȱṍṏṑṓọỏốồổỗộớờởỡợø"),
    ("oe", "œ"),
    ("p", "ṕṗ"),
    ("r", "ŕŗřȑȓṙṛṝṟ"),
    ("s", "śŝşšſșṡṣṥṧṩẛ"),
    ("ss", "ß"),
    ("t", "ţťțṫṭṯṱẗŧ"),
    ("th", "þ"),
    ("u", "ùúûüũūŭůűųưǔǖǘǚǜȕȗṳṵṷṹṻụủứừửữự"),
    ("v", "ṽṿ"),
    ("w", "ŵẁẃẅẇẉẘƿ"),
    ("x", "ẋẍ"),
    ("y", "ýÿŷȳẏẙỳỵỷỹ"),
    ("z", "źżžẑẓẕ"),
];

/// A place and its area. A town's box is a point; `west_deg > east_deg`
/// means the box crosses 180°.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    /// What it is in: "Rhode Island, United States" for a town, the country
    /// for a region, "" for waters and countries.
    pub within: String,
    pub west_deg: f64,
    pub south_deg: f64,
    pub east_deg: f64,
    pub north_deg: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Water,
    Country,
    Region,
    Town,
}

/// One line of the list.
struct Row<'a> {
    kind: Kind,
    /// A country's ISO code, a region's "iso.code", or where a town is.
    code: &'a str,
    name: &'a str,
    /// Split by `;`.
    others: &'a str,
    /// West, south, east, north. `None` for a region that is not found
    /// itself and only says where a town is.
    area: Option<[f64; 4]>,
}

fn parse(line: &str) -> Option<Row<'_>> {
    let mut f = line.split('\t');
    let kind = match f.next()? {
        "W" => Kind::Water,
        "C" => Kind::Country,
        "R" => Kind::Region,
        "T" => Kind::Town,
        _ => return None,
    };
    let (mut code, mut others) = ("", "");
    let name;
    match kind {
        Kind::Country | Kind::Region => {
            code = f.next()?;
            name = f.next()?;
        }
        Kind::Water => {
            name = f.next()?;
            others = f.next()?;
        }
        Kind::Town => {
            name = f.next()?;
            others = f.next()?;
            code = f.next()?;
        }
    }
    let mut num = [0.0; 4];
    let mut n = 0;
    let mut dash = false;
    for v in f {
        if v == "-" && kind == Kind::Region && n == 0 {
            dash = true;
        } else {
            *num.get_mut(n)? = v.parse().ok()?;
            n += 1;
        }
    }
    let area = match (kind, n, dash) {
        (Kind::Town, 2, false) => Some([num[0], num[1], num[0], num[1]]),
        (Kind::Town, _, _) => return None,
        (_, 4, false) => Some(num),
        (Kind::Region, 0, true) => None,
        _ => return None,
    };
    (!name.is_empty()).then_some(Row {
        kind,
        code,
        name,
        others,
        area,
    })
}

/// Lower case and no accents, words split by one space. Other letters are
/// kept as they are, and match nothing in the list.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        // Marks inside a word, and accents written apart.
        if matches!(
            c,
            '\'' | '’' | '‘' | 'ʻ' | 'ʼ' | '`' | '´' | '·' | '\u{300}'..='\u{36f}'
        ) {
            continue;
        }
        if !c.is_alphanumeric() {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(' ');
            gap = false;
        }
        let plain = (!c.is_ascii())
            .then(|| ACCENTS.iter().find(|(_, from)| from.contains(c)))
            .flatten();
        match plain {
            Some((to, _)) => out.push_str(to),
            None => out.push(c),
        }
    }
    out
}

/// How well a name matches.
const WHOLE: u8 = 0;
const START: u8 = 1;
const WORD: u8 = 2;

/// Match `q` (no spaces) against a folded name, from its start or from the
/// start of a later word. Spaces do not count: "sanfran" is "san fran".
fn matches(name: &[u8], q: &[u8]) -> Option<u8> {
    // `Some(true)`: `q` is all that is left of the name.
    let at = |from: &[u8]| {
        let mut left = from.iter().filter(|&&b| b != b' ');
        for c in q {
            if left.next() != Some(c) {
                return None;
            }
        }
        Some(left.next().is_none())
    };
    if let Some(whole) = at(name) {
        return Some(if whole { WHOLE } else { START });
    }
    (1..name.len())
        .any(|i| name[i - 1] == b' ' && at(&name[i..]).is_some())
        .then_some(WORD)
}

/// One place that can be found.
struct Entry {
    /// Where its line starts in `Index::text`.
    line: u32,
    /// Where its folded names start in `Index::folded`: the name (and the
    /// usual names of a country, split by `|`), then the other names, split
    /// by `;` and ended by a newline.
    names: u32,
    /// A country, a water or a large town.
    notable: bool,
}

/// The list, unpacked and folded once.
struct Index {
    text: String,
    folded: String,
    /// In the order places of one rank are listed: countries, large towns,
    /// waters, regions, then the other towns, each in file order.
    entries: Vec<Entry>,
    /// Countries by ISO code and regions by "iso.code": where their names
    /// are in `text`.
    names: HashMap<Box<str>, (u32, u32)>,
}

/// The list's text. Empty if it cannot be unpacked, which the tests rule out.
fn unpack() -> String {
    let mut text = String::new();
    if flate2::read::ZlibDecoder::new(DATA)
        .read_to_string(&mut text)
        .is_err()
    {
        text.clear();
    }
    text.shrink_to_fit();
    text
}

fn country_names(iso: &str) -> &'static str {
    COUNTRY_NAMES
        .iter()
        .find(|(c, _)| *c == iso)
        .map_or("", |(_, names)| names)
}

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let text = unpack();
        let mut folded = String::new();
        let mut names = HashMap::new();
        // In the order of `Index::entries`.
        let mut groups: [Vec<Entry>; 5] = Default::default();
        let mut towns = 0;
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let at = start;
            start += line.len();
            let Some(row) = parse(line.trim_end_matches('\n')) else {
                continue;
            };
            if matches!(row.kind, Kind::Country | Kind::Region) {
                let from = at + (row.name.as_ptr() as usize - line.as_ptr() as usize);
                names.insert(row.code.into(), (from as u32, row.name.len() as u32));
            }
            if row.area.is_none() {
                continue;
            }
            if row.kind == Kind::Town {
                towns += 1;
            }
            let group = match row.kind {
                Kind::Country => 0,
                Kind::Town if towns <= LARGE_TOWNS => 1,
                Kind::Water => 2,
                Kind::Region => 3,
                Kind::Town => 4,
            };
            groups[group].push(Entry {
                line: at as u32,
                names: folded.len() as u32,
                notable: group <= 2,
            });
            folded.push_str(&fold(row.name));
            // A country's usual names count as its name: "America" is the
            // United States before it is a village of that name.
            if row.kind == Kind::Country {
                for usual in country_names(row.code).split(';') {
                    if !usual.is_empty() {
                        folded.push('|');
                        folded.push_str(&fold(usual));
                    }
                }
            }
            for other in row.others.split(';') {
                let other = fold(other);
                if !other.is_empty() {
                    folded.push(';');
                    folded.push_str(&other);
                }
            }
            folded.push('\n');
        }
        folded.shrink_to_fit();
        let entries = groups.into_iter().flatten().collect();
        Index {
            text,
            folded,
            entries,
            names,
        }
    })
}

impl Index {
    fn row(&self, e: &Entry) -> Option<Row<'_>> {
        parse(self.text[e.line as usize..].lines().next()?)
    }

    fn name_of(&self, code: &str) -> Option<&str> {
        self.names
            .get(code)
            .map(|&(from, len)| &self.text[from as usize..(from + len) as usize])
    }

    /// What the place is in, and its country's ISO code.
    fn within<'a>(&self, row: &Row<'a>) -> (String, &'a str) {
        let (region, iso) = match (row.kind, row.code.split_once('.')) {
            (Kind::Water | Kind::Country, _) => return (String::new(), ""),
            (Kind::Region, Some((iso, _))) => (None, iso),
            (Kind::Town, Some((iso, _))) => (self.name_of(row.code), iso),
            (_, None) => (None, row.code),
        };
        let parts: Vec<&str> = region.into_iter().chain(self.name_of(iso)).collect();
        (parts.join(", "), iso)
    }

    /// The places whose name matches `q` and whose `within` has a word
    /// starting with each of `narrow`.
    fn find(&self, q: &str, narrow: &[&str], limit: usize) -> Vec<Place> {
        if q.chars().count() < 2 {
            return Vec::new();
        }
        let q = q.as_bytes();
        // By rank: the whole name (a real one, then an other one), then the
        // start of the name and the start of a later word of notable places,
        // then the same of the rest; in each, a real name before an other.
        let mut hits: [Vec<&Entry>; 10] = Default::default();
        for e in &self.entries {
            let names = &self.folded[e.names as usize..];
            let names = &names.as_bytes()[..names.find('\n').unwrap_or(names.len())];
            let best = names
                .split(|&b| b == b';')
                .enumerate()
                .flat_map(|(i, group)| group.split(|&b| b == b'|').map(move |name| (i, name)))
                .filter_map(|(i, name)| {
                    let how = matches(name, q)?;
                    let tier = match how {
                        WHOLE => 0,
                        _ if e.notable => how,
                        _ => how + 2,
                    };
                    Some(tier * 2 + u8::from(i > 0))
                })
                .min();
            if let Some(rank) = best {
                hits[usize::from(rank)].push(e);
            }
        }
        let mut out: Vec<Place> = Vec::new();
        for e in hits.into_iter().flatten() {
            if out.len() >= limit {
                break;
            }
            let Some(row) = self.row(e) else { continue };
            let Some([west_deg, south_deg, east_deg, north_deg]) = row.area else {
                continue;
            };
            let (within, iso) = self.within(&row);
            if !narrow.is_empty() {
                let hay = fold(&format!("{within} {}", country_names(iso)));
                if !narrow
                    .iter()
                    .all(|w| matches(hay.as_bytes(), w.as_bytes()).is_some())
                {
                    continue;
                }
            }
            if out.iter().any(|p| p.name == row.name && p.within == within) {
                continue;
            }
            out.push(Place {
                name: row.name.to_string(),
                within,
                west_deg,
                south_deg,
                east_deg,
                north_deg,
            });
        }
        out
    }
}

/// The towns by one-degree cell (row, column): latitude, longitude, name.
type Towns = HashMap<(i16, i16), Vec<(f32, f32, Box<str>)>>;

fn towns() -> &'static Towns {
    static TOWNS: OnceLock<Towns> = OnceLock::new();
    TOWNS.get_or_init(|| {
        let mut towns = Towns::new();
        for row in unpack().lines().filter_map(parse) {
            let (Kind::Town, Some([lon, lat, _, _])) = (row.kind, row.area) else {
                continue;
            };
            let cell = (lat.floor() as i16, lon.floor() as i16);
            towns
                .entry(cell)
                .or_default()
                .push((lat as f32, lon as f32, row.name.into()));
        }
        towns
    })
}

/// Read the towns now, so that the first [`nearest_town`] does not wait.
pub fn warm() {
    towns();
}

/// The name of the town nearest to `at`, at most `within_nm` away. `None`
/// when there is none, or `at` is not a place on earth. No network.
pub fn nearest_town(at: LatLon, within_nm: f64) -> Option<&'static str> {
    if !(at.lat.abs() <= 90.0 && at.lon.abs() <= 180.0) {
        return None;
    }
    let rows = within_nm / 60.0;
    // Degrees of longitude grow near the poles.
    let cols = (rows / at.lat.to_radians().cos().max(0.05)).min(180.0);
    let mut best: Option<(f64, &str)> = None;
    for row in (at.lat - rows).floor() as i16..=(at.lat + rows).floor() as i16 {
        for col in (at.lon - cols).floor() as i32..=(at.lon + cols).floor() as i32 {
            let col = ((col + 180).rem_euclid(360) - 180) as i16;
            for (lat, lon, name) in towns().get(&(row, col)).into_iter().flatten() {
                let town = LatLon {
                    lat: f64::from(*lat),
                    lon: f64::from(*lon),
                };
                let nm = distance_nm(at, town);
                if nm <= within_nm && best.is_none_or(|(d, _)| nm < d) {
                    best = Some((nm, name));
                }
            }
        }
    }
    best.map(|(_, name)| name)
}

/// At most `limit` places for what the user typed, best first. Words after a
/// comma narrow by what the place is in ("newport, wales"). No network.
pub fn search(query: &str, limit: usize) -> Vec<Place> {
    if limit == 0 || query.len() > MAX_QUERY_BYTES {
        return Vec::new();
    }
    let (name, after) = match query.split_once(',') {
        Some((name, after)) => (name, Some(after)),
        None => (query, None),
    };
    let name = fold(name);
    let words: Vec<&str> = name.split(' ').collect();
    if let Some(after) = after {
        let after = fold(after);
        let narrow: Vec<&str> = after.split(' ').filter(|w| !w.is_empty()).collect();
        return index().find(&words.concat(), &narrow, limit);
    }
    let found = index().find(&words.concat(), &[], limit);
    if !found.is_empty() || words.len() > MAX_SPLIT_WORDS {
        return found;
    }
    // "newport rhode island": the longest start that is a name, narrowed by
    // the rest.
    (1..words.len())
        .rev()
        .map(|k| index().find(&words[..k].concat(), &words[k..], limit))
        .find(|found| !found.is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(q: &str) -> Vec<(String, String)> {
        search(q, 6)
            .into_iter()
            .map(|p| (p.name, p.within))
            .collect()
    }

    fn first(q: &str) -> (String, String) {
        found(q)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("nothing for {q:?}"))
    }

    fn pair(name: &str, within: &str) -> (String, String) {
        (name.into(), within.into())
    }

    #[test]
    fn the_nearest_town() {
        let at = |lat, lon| LatLon { lat, lon };
        assert_eq!(nearest_town(at(50.763, -1.298), 10.0), Some("Cowes"));
        assert_eq!(nearest_town(at(45.0, -30.0), 10.0), None);
        assert_eq!(nearest_town(at(f64::NAN, 0.0), 10.0), None);
        assert_eq!(nearest_town(at(89.9, 180.0), 10.0), None);
    }

    #[test]
    fn a_town_by_its_name_and_by_another_name() {
        let want = pair("Mumbai", "Maharashtra, India");
        assert_eq!(first("Mumbai"), want);
        assert_eq!(first("mumbai"), want);
        assert_eq!(first("bombay"), want);
        let p = &search("Mumbai", 1)[0];
        assert_eq!((p.west_deg, p.south_deg), (p.east_deg, p.north_deg));
        assert!((p.west_deg - 72.88).abs() < 0.1 && (p.south_deg - 19.07).abs() < 0.1);
    }

    #[test]
    fn waters_regions_and_accents() {
        assert_eq!(first("solent"), pair("Solent", ""));
        assert!(search("solent", 1)[0].west_deg < -1.0);
        assert_eq!(first("england"), pair("England", "United Kingdom"));
        assert_eq!(first("gothenburg").0, "Gothenburg");
        assert_eq!(first("göteborg").0, "Gothenburg");
        assert_eq!(first("GÖTEBORG").0, "Gothenburg");
        assert_eq!(first("goteborg").0, "Gothenburg");
    }

    #[test]
    fn words_start_a_match() {
        let has = |q: &str, name: &str| {
            let f = found(q);
            assert!(f.iter().any(|p| p.0 == name), "{q:?}: {f:?}");
        };
        // A later word ranks after every "York...", so ask for them all.
        let all = search("york", usize::MAX);
        assert!(all.iter().any(|p| p.name == "New York City"));
        has("san fran", "San Francisco");
        has("sanfran", "San Francisco");
        has("biscay", "Bay of Biscay");
        // Not from the middle of a word.
        assert!(found("olent").iter().all(|p| p.0 != "Solent"));
    }

    #[test]
    fn whole_name_then_start_then_later_word() {
        let f = found("solent");
        assert_eq!(f[0].0, "Solent");
        let f = found("bay of b");
        assert_eq!(f[0].0, "Bay of Biscay", "{f:?}");
    }

    #[test]
    fn countries_waters_and_large_towns_before_small_places() {
        let in_six = |q: &str, name: &str| {
            let f = found(q);
            assert!(f.iter().any(|p| p.0 == name), "{q:?}: {f:?}");
        };
        // A short start: the large town, not the water of the same start.
        assert_eq!(first("lon").0, "London", "{:?}", found("lon"));
        in_six("par", "Paris");
        // The start of a later word of a large town is found too.
        in_six("york", "New York City");
        assert_eq!(first("york").0, "York");
        assert_eq!(first("solent"), pair("Solent", ""));
        assert_eq!(first("bombay"), pair("Mumbai", "Maharashtra, India"));
        assert_eq!(first("england"), pair("England", "United Kingdom"));
        in_six("balt", "Baltic Sea");
        in_six("balt", "Baltimore");
        // Of two small towns of one name, the larger first.
        let f = found("cowes");
        let at = |part: &str| f.iter().position(|p| p.0 == "Cowes" && p.1.contains(part));
        assert!(at("United Kingdom").is_some(), "{f:?}");
        assert!(
            at("United Kingdom") < at("Australia") || at("Australia").is_none(),
            "{f:?}"
        );
    }

    #[test]
    fn a_comma_narrows_by_what_the_place_is_in() {
        let wales = pair("Newport", "Wales, United Kingdom");
        let rhode = pair("Newport", "Rhode Island, United States");
        assert_eq!(first("newport, wales"), wales);
        // "Wales" starts a word of "New South Wales" too; no other Newport.
        assert!(
            found("newport, wales")
                .iter()
                .all(|p| p.1.contains("Wales"))
        );
        assert_eq!(first("newport, rhode"), rhode);
        assert_eq!(first("Newport,Rhode Island"), rhode);
        assert_eq!(first("newport rhode island"), rhode);
        assert_eq!(first("newport wales"), wales);
        assert_eq!(first("newport, usa").0, "Newport");
        assert!(
            found("newport, usa")
                .iter()
                .all(|p| p.1.ends_with("United States"))
        );
        assert!(found("newport, narnia").is_empty());
        assert!(found("newport,").iter().any(|p| p == &rhode));
    }

    #[test]
    fn countries_answer_to_their_usual_names() {
        for (q, name) in [
            ("uk", "United Kingdom"),
            ("Britain", "United Kingdom"),
            ("great britain", "United Kingdom"),
            ("usa", "United States"),
            ("U.S.A.", "United States"),
            ("us", "United States"),
            ("america", "United States"),
            ("holland", "The Netherlands"),
            ("netherlands", "The Netherlands"),
            ("turkey", "Turkey"),
            ("uae", "United Arab Emirates"),
        ] {
            assert_eq!(first(q), pair(name, ""), "{q}");
        }
    }

    #[test]
    fn no_match_and_limits() {
        assert!(found("zzqxj").is_empty());
        assert!(found("").is_empty());
        assert!(found("m").is_empty());
        assert!(search("san", 0).is_empty());
        assert_eq!(search("san", 3).len(), 3);
        assert_eq!(search("san", 6).len(), 6);
        for q in ["san", "newport", "port", "bombay", "channel islands"] {
            let f = found(q);
            for (i, a) in f.iter().enumerate() {
                assert!(!f[i + 1..].contains(a), "{q}: {f:?}");
            }
        }
    }

    #[test]
    fn odd_input_does_not_panic() {
        let long = "a".repeat(10_000);
        let words = "a ".repeat(5_000);
        let commas = ",".repeat(10_000);
        for q in [
            "",
            " ",
            ",",
            ",,,",
            ", wales",
            "newport,,,",
            "🚤",
            "🚤🚤, 🚤",
            "İİ",
            "ß",
            "ǅ",
            "a\0b",
            "\n\t",
            "'’ʻ",
            "東京",
            long.as_str(),
            words.as_str(),
            commas.as_str(),
        ] {
            let _ = search(q, 6);
            let _ = search(q, usize::MAX);
        }
    }

    #[test]
    fn every_line_parses_and_every_box_is_in_range() {
        let text = unpack();
        assert!(text.lines().count() > 50_000);
        for line in text.lines() {
            let row = parse(line).unwrap_or_else(|| panic!("bad line: {line}"));
            if let Some([w, s, e, n]) = row.area {
                assert!(
                    (-180.0..=180.0).contains(&w)
                        && (-180.0..=180.0).contains(&e)
                        && (-90.0..=90.0).contains(&s)
                        && (-90.0..=90.0).contains(&n)
                        && s <= n,
                    "{line}"
                );
            }
        }
    }

    #[test]
    fn every_letter_in_the_names_folds_to_ascii() {
        let mut missed = std::collections::BTreeSet::new();
        for line in unpack().lines() {
            let row = parse(line).unwrap();
            for name in std::iter::once(row.name).chain(row.others.split(';')) {
                for c in name.chars().filter(|c| c.is_alphabetic()) {
                    if !fold(c.encode_utf8(&mut [0; 4])).is_ascii() {
                        missed.insert(c);
                    }
                }
            }
        }
        assert!(missed.is_empty(), "add to the table: {missed:?}");
    }

    /// `cargo test --release -p dhruva-engine --lib places -- --ignored --nocapture`
    #[test]
    #[ignore = "timing"]
    fn timing() {
        use std::time::Instant;
        let t = Instant::now();
        let ix = index();
        println!("first load: {:?}", t.elapsed());
        println!(
            "bytes: text {} + folded {} + entries {} + regions and countries ~{}",
            ix.text.len(),
            ix.folded.capacity(),
            ix.entries.capacity() * std::mem::size_of::<Entry>(),
            ix.names.capacity() * std::mem::size_of::<(Box<str>, (u32, u32))>(),
        );
        for q in [
            "mu",
            "san",
            "newport",
            "newport rhode island",
            "zzqxj",
            "a b c d e f g h",
        ] {
            let t = Instant::now();
            for _ in 0..20 {
                std::hint::black_box(search(q, 6));
            }
            println!("{q:?}: {:?} {:?}", t.elapsed() / 20, found(q));
        }
    }
}
