// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Stub: publishes a wind field and reads it back through the unstable
//! `fields` interface (spec §7.5). It only has to build; a stage 4 host
//! refuses it at load.

wit_bindgen::generate!({
    world: "fields-stub",
    path: "wit",
    features: ["fields"],
    generate_all,
});

use dhruva::plugin::fields::{
    Bbox, FieldLevel, FieldMeta, FieldQuantity, Grid, list_fields, publish, read_grid, sample,
};
use dhruva::plugin::types::*;
use exports::dhruva::plugin::guest::Guest;

struct FieldsStub;

impl Guest for FieldsStub {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let area = Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 1.0,
            east_deg: 1.0,
        };
        let meta = FieldMeta {
            dataset: "stub.run1".to_string(),
            quantity: FieldQuantity::WindMps,
            level: FieldLevel::HeightM(10.0),
            part: 0,
            run_time_ms: 0,
            valid_times_ms: vec![0],
            source: "stub".to_string(),
        };
        let grid = Grid {
            area,
            columns: 2,
            rows: 2,
            values: vec![1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        };
        let id = publish(&meta, &[grid]).map_err(|e| format!("{e:?}"))?;
        let at = LatLon {
            lat_deg: 0.5,
            lon_deg: 0.5,
        };
        let _ = sample(std::slice::from_ref(&id), &[at], 0);
        let _ = read_grid(&id, area, 0, 0);
        let _ = list_fields();
        Err("stub".to_string())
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

export!(FieldsStub);
