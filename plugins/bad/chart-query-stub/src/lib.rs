// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Stub: checks one segment, asks for a safety mask and reads the safety
//! depth through the unstable `chart-query` interface (spec §7.5). It only
//! has to build; a stage 4 host refuses it at load.

wit_bindgen::generate!({
    world: "chart-query-stub",
    path: "wit",
    features: ["chart-query"],
    generate_all,
});

use dhruva::plugin::chart_query::{
    CheckOptions, MaskArea, Segment, check_segments, safety_depth_m, safety_mask,
};
use dhruva::plugin::types::*;
use exports::dhruva::plugin::guest::Guest;

struct ChartQueryStub;

impl Guest for ChartQueryStub {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let depth = safety_depth_m().map_err(|e| format!("{e:?}"))?;
        let options = CheckOptions {
            min_depth_m: depth,
            clearance_m: 185.2,
        };
        let seg = Segment {
            from: LatLon {
                lat_deg: 60.0,
                lon_deg: 0.0,
            },
            to: LatLon {
                lat_deg: 60.0,
                lon_deg: 5.0,
            },
        };
        let r = check_segments(&[seg], options).map_err(|e| format!("{e:?}"))?;
        let area = MaskArea {
            south_deg: 59.0,
            west_deg: 0.0,
            north_deg: 61.0,
            east_deg: 5.0,
        };
        let _ = safety_mask(area, 0.05, options);
        Err(format!("first: {:?}", r.first().map(|x| x.class)))
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(_name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no commands".to_string())
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

export!(ChartQueryStub);
