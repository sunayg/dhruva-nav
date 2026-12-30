// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The plugin: glue between the host API and `geometry`.

use crate::geometry::{Pos, RING_POINTS, ring_points};
use dhruva_plugin_sdk::prelude::*;
use serde::Deserialize;
use std::cell::RefCell;

const LAYER: &str = "rings";
const BOAT_TEXT: &str = "Boat position";
const PANEL: &str = "main";

/// The settings page, as the JSON Schema subset of spec §9.7.
const SETTINGS_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "mark_name": {
      "type": "string",
      "title": "Mark name",
      "description": "Name or id of the saved mark to draw the rings around. Empty means the boat."
    },
    "ring_step_nm": {
      "type": "number",
      "title": "Ring step",
      "x-unit": "nm",
      "minimum": 0.1,
      "maximum": 10,
      "default": 1
    },
    "rings": {
      "type": "integer",
      "title": "Number of rings",
      "minimum": 1,
      "maximum": 10,
      "default": 3
    }
  }
}"#;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct Settings {
    mark_name: String,
    ring_step_nm: f64,
    rings: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mark_name: String::new(),
            ring_step_nm: 1.0,
            rings: 3,
        }
    }
}

impl Settings {
    /// Settings from the host's JSON. A bad value falls back to the default
    /// and the numbers are held inside the ranges of the schema.
    fn parse(json: &str) -> Settings {
        let mut s: Settings = serde_json::from_str(json).unwrap_or_default();
        s.ring_step_nm = if s.ring_step_nm.is_finite() {
            s.ring_step_nm.clamp(0.1, 10.0)
        } else {
            1.0
        };
        s.rings = s.rings.clamp(1, 10);
        s
    }
}

#[derive(Default)]
struct State {
    settings: Settings,
    /// The rings are around the boat, so they follow its fixes.
    centred_on_boat: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn warn(text: String) {
    log::log(&LogLine {
        level: LogLevel::Warn,
        text,
    });
}

fn pos_of(m: &MarkData) -> Pos {
    Pos {
        lat_deg: m.at.lat_deg,
        lon_deg: m.at.lon_deg,
    }
}

/// Half the side of the box searched for marks around the boat, in degrees.
const SEARCH_HALF_DEG: f64 = 0.5;
/// Most marks one read returns.
const MAX_MARKS: u16 = 300;

/// Where the rings go. `mark_name` may be a mark id (read by id) or a mark
/// name (looked up among the marks near the boat). If there is no such
/// mark, the boat. Also says what it used, for the panel.
fn find_centre(s: &Settings) -> Option<(Pos, String)> {
    if !s.mark_name.is_empty() {
        match routes::read_mark(&s.mark_name) {
            Ok(Some(m)) => return Some((pos_of(&m), format!("Mark {}", m.name))),
            Ok(None) => {}
            Err(e) => warn(format!("Cannot read the mark: {e:?}")),
        }
    }
    let fix = match nav::latest_fix() {
        Ok(Some(fix)) => Some(fix),
        _ => None,
    };
    if let (Some(fix), false) = (&fix, s.mark_name.is_empty()) {
        let area = GeoBox {
            south_deg: fix.at.lat_deg - SEARCH_HALF_DEG,
            west_deg: fix.at.lon_deg - SEARCH_HALF_DEG,
            north_deg: fix.at.lat_deg + SEARCH_HALF_DEG,
            east_deg: fix.at.lon_deg + SEARCH_HALF_DEG,
        };
        match routes::read_marks_in_box(area, MAX_MARKS) {
            Ok(marks) => {
                if let Some(m) = marks.iter().find(|m| m.name == s.mark_name) {
                    return Some((pos_of(m), format!("Mark {}", m.name)));
                }
            }
            Err(e) => warn(format!("Cannot read marks: {e:?}")),
        }
    }
    fix.map(|fix| {
        (
            Pos {
                lat_deg: fix.at.lat_deg,
                lon_deg: fix.at.lon_deg,
            },
            BOAT_TEXT.to_string(),
        )
    })
}

/// "1", "0.5", "2.5": no trailing zeros.
fn nm_text(nm: f64) -> String {
    let s = format!("{:.2}", (nm * 100.0).round() / 100.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn ring_feature(centre: Pos, radius_nm: f64) -> Option<Feature> {
    let pts = ring_points(centre, radius_nm);
    let first = *pts.first()?;
    let mut points: Vec<LatLon> = pts
        .iter()
        .map(|p| LatLon {
            lat_deg: p.lat_deg,
            lon_deg: p.lon_deg,
        })
        .collect();
    debug_assert_eq!(points.len(), RING_POINTS);
    // Close the circle.
    points.push(LatLon {
        lat_deg: first.lat_deg,
        lon_deg: first.lon_deg,
    });
    let label = format!("{} nm", nm_text(radius_nm));
    Some(Feature {
        id: Some(format!("ring-{}", nm_text(radius_nm))),
        details: Some(format!("Range ring, {label}")),
        role: ColourRole::Primary,
        geometry: Geometry::Polyline(PolylineGeometry {
            points,
            width_mm: 0.4,
            style: LineStyle::Solid,
            label: Some(label),
        }),
    })
}

fn panel_tree(s: &Settings, centre_text: &str) -> UiTree {
    Node::new(
        "root",
        UiKind::Column,
        vec![
            Node::new(
                "facts",
                UiKind::Facts(vec![
                    ("Centre".to_string(), centre_text.to_string()),
                    ("Rings".to_string(), s.rings.to_string()),
                    (
                        "Step".to_string(),
                        format!("{} nm", nm_text(s.ring_step_nm)),
                    ),
                ]),
                vec![],
            ),
            Node::new(
                "refresh",
                UiKind::Button(UiButton {
                    label: "Refresh".to_string(),
                    style: ButtonStyle::Normal,
                }),
                vec![],
            ),
        ],
    )
    .flatten()
}

/// Reads the centre, publishes the layer and updates the panel.
fn redraw() {
    let settings = STATE.with(|st| st.borrow().settings.clone());
    let found = find_centre(&settings);
    STATE.with(|st| {
        st.borrow_mut().centred_on_boat = found.as_ref().is_some_and(|(_, t)| t == BOAT_TEXT);
    });
    let (features, centre_text) = match &found {
        Some((centre, text)) => (
            (1..=settings.rings)
                .filter_map(|i| ring_feature(*centre, f64::from(i) * settings.ring_step_nm))
                .collect(),
            text.clone(),
        ),
        None => (Vec::new(), "No mark or position".to_string()),
    };
    if let Err(e) = layers::set_layer(&LayerData {
        layer: LAYER.to_string(),
        features,
    }) {
        warn(format!("Cannot publish the rings: {e:?}"));
    }
    if let Err(e) = ui::set_panel(PANEL, &panel_tree(&settings, &centre_text)) {
        warn(format!("Cannot update the panel: {e:?}"));
    }
}

struct RangeRings;

impl Guest for RangeRings {
    fn init(ctx: InitContext) -> Result<Offers, String> {
        STATE.with(|st| st.borrow_mut().settings = Settings::parse(&ctx.settings_json));
        let offers = Offers {
            layers: vec![LayerInfo {
                id: LAYER.to_string(),
                name: "Range rings".to_string(),
            }],
            panels: vec![PanelInfo {
                id: PANEL.to_string(),
                title: "Range rings".to_string(),
                menu: true,
            }],
            commands: vec![CommandInfo {
                name: "redraw".to_string(),
                title: "Redraw the rings".to_string(),
                effect: EffectClass::Reads,
                is_job: false,
                takes_position: false,
            }],
            settings_schema: Some(SETTINGS_SCHEMA.to_string()),
            // Fixes only matter when the rings follow the boat; the engine
            // coalesces them to one a second.
            wants: vec![EventKind::SettingsChanged, EventKind::Fix],
        };
        // Best effort: a refusal is only logged.
        redraw();
        Ok(offers)
    }

    fn on_event(e: Event) {
        match e {
            Event::SettingsChanged(json) => {
                STATE.with(|st| st.borrow_mut().settings = Settings::parse(&json));
                redraw();
            }
            Event::Fix(_) if STATE.with(|st| st.borrow().centred_on_boat) => redraw(),
            _ => {}
        }
    }

    fn on_ui(panel: String, node: String, action: UiAction) {
        if panel == PANEL && node == "refresh" && matches!(action, UiAction::Press) {
            redraw();
        }
    }

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        match name.as_str() {
            "redraw" => {
                redraw();
                Ok(Value::Text("redrawn".to_string()))
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown job {name}"))
    }
}

dhruva_plugin_sdk::export_plugin!(RangeRings);
