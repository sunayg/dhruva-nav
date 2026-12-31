// SPDX-License-Identifier: GPL-3.0-or-later

//! S-52 colour tables: one RGB value per colour token, per colour mode.

use std::collections::HashMap;

use dhruva_core::ColourMode;

use crate::lift::{Kind, lift};

/// Returned for a token the library does not know: loud magenta, so a
/// missing colour shows up instead of vanishing. Its green channel is 0, so
/// it is not white at night either.
pub const UNKNOWN_COLOUR: [u8; 4] = [255, 0, 255, 255];

/// A night colour is "white" if every channel is at least this.
const NIGHT_WHITE_MIN: u8 = 180;
/// Such a colour is scaled so its largest channel is this.
const NIGHT_WHITE_MAX: u8 = 120;

/// Dhruva's own Night colours for chart areas, used in place of the S-52
/// ones. The S-52 table gives the depths, land and drying areas near blacks
/// that look the same on a dimmed screen. Here the water goes from near
/// black (deep) to dark blue (shallow), drying is dark green and land dark
/// brown. Places with no depth data are a neutral grey: unknown must not look
/// like deep water. Day and Dusk keep the S-52 colours. The tests keep any
/// two of no-data, the four depths, drying and land at least 7 apart (CIE76),
/// and no-data at least 10 from the other six.
const NIGHT_AREAS: [(&str, [u8; 3]); 9] = [
    ("NODTA", [35, 36, 38]), // no depth data: a neutral grey, as by Day
    ("DEPDW", [4, 5, 7]),    // deep water
    ("DEPMD", [7, 16, 26]),  // medium deep
    ("DEPMS", [10, 27, 47]), // medium shallow
    ("DEPVS", [14, 38, 68]), // very shallow
    ("DEPIT", [18, 38, 28]), // drying
    ("LANDA", [38, 29, 17]), // land
    ("CHBRN", [47, 36, 18]), // built-up areas
    ("LANDF", [88, 68, 32]), // land features
];

/// Dhruva's own token, not in S-52: the dotted edge of a CM93 danger area.
/// By Day and Dusk it is the S-52 edge colour, `CHBLK`. At Night a grey edge
/// is faint and often the only sign of the danger, so it takes the colour of
/// the isolated danger mark, `ISDNG`.
pub(crate) const DANGER_EDGE: &str = "DNGED";

/// Colour values for the three colour modes, indexed by colour id.
#[derive(Debug, Clone)]
pub(crate) struct ColourTables {
    tokens: Vec<String>,
    index: HashMap<String, usize>,
    day: Vec<[u8; 4]>,
    dusk: Vec<[u8; 4]>,
    night: Vec<[u8; 4]>,
}

impl ColourTables {
    /// Builds the tables. `day` fixes the token order; `dusk` and `night`
    /// must give a value for every day token. `NIGHT_AREAS` replaces its
    /// Night values, and Night values get the no-white rule.
    pub(crate) fn new(
        day: Vec<(String, [u8; 3])>,
        dusk: &HashMap<String, [u8; 3]>,
        night: &HashMap<String, [u8; 3]>,
    ) -> Result<Self, String> {
        let mut tokens = Vec::with_capacity(day.len());
        let mut index = HashMap::with_capacity(day.len());
        let mut day_v = Vec::with_capacity(day.len());
        let mut dusk_v = Vec::with_capacity(day.len());
        let mut night_v = Vec::with_capacity(day.len());
        for (token, rgb) in day {
            if index.contains_key(&token) {
                return Err(format!("colour {token} given twice in DAY_BRIGHT"));
            }
            let dk = dusk
                .get(&token)
                .ok_or_else(|| format!("colour {token} missing from DUSK"))?;
            let nt = night
                .get(&token)
                .ok_or_else(|| format!("colour {token} missing from NIGHT"))?;
            let nt = NIGHT_AREAS
                .iter()
                .find(|(t, _)| *t == token)
                .map_or(nt, |(_, own)| own);
            let (dk, nt) = match lift_factor(&token) {
                Some(f) => (
                    lift(*dk, ColourMode::Dusk, Kind::Table, f),
                    lift(
                        *nt,
                        ColourMode::Night,
                        Kind::Table,
                        f * night_factor(&token),
                    ),
                ),
                None => (*dk, *nt),
            };
            index.insert(token.clone(), tokens.len());
            tokens.push(token);
            day_v.push(opaque(rgb));
            dusk_v.push(opaque(dk));
            night_v.push(opaque(night_safe(nt)));
        }
        if let (Some(&edge), Some(&mark)) = (index.get("CHBLK"), index.get("ISDNG")) {
            index.insert(DANGER_EDGE.to_string(), tokens.len());
            tokens.push(DANGER_EDGE.to_string());
            day_v.push(day_v[edge]);
            dusk_v.push(dusk_v[edge]);
            night_v.push(night_v[mark]);
        }
        Ok(Self {
            tokens,
            index,
            day: day_v,
            dusk: dusk_v,
            night: night_v,
        })
    }

    pub(crate) fn tokens(&self) -> &[String] {
        &self.tokens
    }

    pub(crate) fn colour(&self, token: &str, mode: ColourMode) -> [u8; 4] {
        let Some(&i) = self.index.get(token) else {
            return UNKNOWN_COLOUR;
        };
        match mode {
            ColourMode::Day => self.day[i],
            ColourMode::Dusk => self.dusk[i],
            ColourMode::Night => self.night[i],
        }
    }
}

/// The tokens whose Dusk and Night colours are lifted (marks, lines and
/// text; areas are not lifted), with a factor on the table gain.
/// Area boundaries stay quieter than dangers.
fn lift_factor(token: &str) -> Option<f32> {
    Some(match token {
        "CHMGD" | "DEPCN" => 0.7,
        "CHMGF" | "TRFCD" | "TRFCF" => 0.6,
        "CHGRF" => 0.8,
        "CHGRD" => 0.9,
        "CHBLK" => 1.2,
        "CHRED" | "CHGRN" | "CHYLW" | "LITRD" | "LITGN" | "LITYW" | "ISDNG" | "DNGHL" | "CSTLN"
        | "SNDG1" | "SNDG2" | "DEPSC" | "CHCOR" | "NINFO" => 1.0,
        _ => return None,
    })
}

/// A further factor at Night only. The Night gains went up by 1.25 for the
/// lighter areas; area boundaries and the depth contour stay as bright as
/// they were.
fn night_factor(token: &str) -> f32 {
    match token {
        "CHMGD" | "CHMGF" | "TRFCD" | "TRFCF" | "DEPCN" => 0.8,
        _ => 1.0,
    }
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

/// The night no-white rule: a colour whose three channels are all at least
/// 180 is scaled down so its largest channel is 120.
pub(crate) fn night_safe(rgb: [u8; 3]) -> [u8; 3] {
    if rgb.iter().any(|&c| c < NIGHT_WHITE_MIN) {
        return rgb;
    }
    let max = f32::from(rgb.into_iter().max().unwrap_or(NIGHT_WHITE_MIN));
    let scale = f32::from(NIGHT_WHITE_MAX) / max;
    rgb.map(|c| (f32::from(c) * scale).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_safe_scales_only_light_colours() {
        assert_eq!(night_safe([200, 220, 240]), [100, 110, 120]);
        assert_eq!(night_safe([255, 255, 255]), [120, 120, 120]);
        assert_eq!(night_safe([180, 180, 180]), [120, 120, 120]);
        assert_eq!(night_safe([179, 255, 255]), [179, 255, 255]);
        assert_eq!(night_safe([0, 0, 0]), [0, 0, 0]);
    }
}
