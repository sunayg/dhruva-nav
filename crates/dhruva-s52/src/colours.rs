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
    /// must give a value for every day token. Night values get the
    /// no-white rule.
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
            let (dk, nt) = match lift_factor(&token) {
                Some(f) => (
                    lift(*dk, ColourMode::Dusk, Kind::Table, f),
                    lift(*nt, ColourMode::Night, Kind::Table, f),
                ),
                None => (*dk, *nt),
            };
            index.insert(token.clone(), tokens.len());
            tokens.push(token);
            day_v.push(opaque(rgb));
            dusk_v.push(opaque(dk));
            night_v.push(opaque(night_safe(nt)));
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
/// text; areas keep their S-52 colours), with a factor on the table gain.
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
