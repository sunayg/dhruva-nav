use dhruva_charts::{BuiltinBasemap, ChartSource, Cm93Set, PREPARED_CACHE_BYTES, PreparedCache};
use dhruva_core::{Bounds, LatLon, TileId};
use dhruva_engine::plugins::chart_query::{CellRef, ChartData, ChartQuery, cm93_rank};
use dhruva_plugin_protocol as p;
use dhruva_plugin_sdk::dhruva::plugin::{chart_query as w, fields as f, types as t};
use routing_plugin::{chart::ChartCalls, fields::FieldSource, job};
use std::{cell::{Cell, RefCell}, path::PathBuf, sync::Arc, time::{Duration, Instant}};

struct Real { set: Option<Cm93Set>, base: BuiltinBasemap }
impl ChartData for Real {
    fn generation(&self) -> u64 { 1 }
    fn cells_in(&self, _: &Bounds) -> Vec<CellRef> { vec![] }
    fn cells_for_tile(&self, id: TileId) -> Vec<CellRef> {
        let Some(s) = &self.set else { return vec![] };
        s.finest_cells_for(id).cells.into_iter().map(|(l, path, cell)| CellRef {
            name: path.display().to_string(), rank: cm93_rank(l), cell }).collect()
    }
    fn base_land(&self, b: &Bounds) -> Vec<Vec<Vec<LatLon>>> { self.base.land_in(b) }
    fn safety_depth_m(&self) -> f64 { 5.0 }
}
struct H { q: ChartQuery, t0: Instant, win: Cell<(Instant, u32)>, n: Cell<[u32; 5]>, said: RefCell<String> }
impl H {
    // the engine's 100 calls a second
    fn rate(&self) -> Result<(), t::HostError> {
        let (s, n) = self.win.get();
        if s.elapsed() >= Duration::from_secs(1) { self.win.set((Instant::now(), 1)); return Ok(()) }
        if n >= 100 { self.bump(0); return Err(t::HostError::RateLimited) }
        self.win.set((s, n + 1)); Ok(())
    }
    fn bump(&self, i: usize) { let mut n = self.n.get(); n[i] += 1; self.n.set(n) }
    fn err(&self, e: p::HostError) -> t::HostError {
        match e { p::HostError::Busy => { self.bump(1); t::HostError::Busy } p::HostError::TooLarge => t::HostError::TooLarge,
            e => t::HostError::Failed(format!("{e:?}")) }
    }
}
fn o(o: &w::CheckOptions) -> p::ChartOptions { p::ChartOptions { min_depth_m: o.min_depth_m, clearance_m: o.clearance_m } }
fn pt(a: t::LatLon) -> p::LatLon { p::LatLon { lat_deg: a.lat_deg, lon_deg: a.lon_deg } }
impl ChartCalls for H {
    fn check_segments(&self, s: &[w::Segment], op: &w::CheckOptions) -> Result<Vec<w::SegmentResult>, t::HostError> {
        self.rate()?; self.bump(2);
        let s: Vec<_> = s.iter().map(|s| p::ChartSegment { from: pt(s.from), to: pt(s.to) }).collect();
        let r = self.q.check_segments(&s, &o(op)).map_err(|e| self.err(e))?;
        Ok(r.into_iter().map(|r| w::SegmentResult {
            class: match r.class { p::SegmentClass::Land => w::SegmentClass::Land, p::SegmentClass::Shallow => w::SegmentClass::Shallow,
                p::SegmentClass::Unknown => w::SegmentClass::Unknown, p::SegmentClass::Clear => w::SegmentClass::Clear },
            first_fail: r.first_fail.map(|a| t::LatLon { lat_deg: a.lat_deg, lon_deg: a.lon_deg }), base_map_only: r.base_map_only }).collect())
    }
    fn safety_mask(&self, a: w::MaskArea, cell_deg: f64, op: &w::CheckOptions) -> Result<w::SafetyGrid, t::HostError> {
        self.rate()?; self.bump(3);
        let b = p::MaskArea { south_deg: a.south_deg, west_deg: a.west_deg, north_deg: a.north_deg, east_deg: a.east_deg };
        let g = self.q.safety_mask(&b, cell_deg, &o(op)).map_err(|e| self.err(e))?;
        Ok(w::SafetyGrid { area: a, cell_deg: g.cell_deg, columns: g.columns, rows: g.rows, cells: g.cells })
    }
    fn safety_depth_m(&self) -> Result<f64, t::HostError> { Ok(5.0) }
}
impl FieldSource for H {
    fn list_fields(&self) -> Result<Vec<f::FieldInfo>, t::HostError> { Ok(vec![]) }
    fn read_grid(&self, _: &str, _: f::Bbox, _: i64, _: i64) -> Result<f::GridSet, t::HostError> { Err(t::HostError::NotFound) }
}
impl job::JobIo for H {
    fn cancelled(&self) -> bool { false }
    fn report(&self, _: Option<f32>, s: &str) {
        if *self.said.borrow() != s { println!("{:7.1}s {s}  {:?}", self.t0.elapsed().as_secs_f64(), self.n.get()); *self.said.borrow_mut() = s.into(); }
    }
    fn elapsed_s(&self) -> f64 { self.t0.elapsed().as_secs_f64() }
    fn sleep_ms(&self, ms: u64) { std::thread::sleep(Duration::from_millis(ms)) }
    fn show_isochrones(&self, _: Vec<dhruva_plugin_sdk::prelude::timed_layers::TimedFeature>) {}
}
impl job::Host for H { fn read_file(&self, n: &str) -> Result<Vec<u8>, String> { Err(n.into()) } }
fn main() {
    let one = std::env::args().nth(1).is_some();
    for (tws, from) in [(12, 330), (8, 270), (15, 180)].into_iter().take(if one { 1 } else { 3 }) {
        // a cold start each time: nothing kept from the run before
        let tmp = tempfile::tempdir().unwrap();
        let set = std::env::var("DHRUVA_TEST_CM93").ok().map(|r| {
            let r = PathBuf::from(r);
            let d = dhruva_cm93::Dictionary::find(&r, r.parent().unwrap()).unwrap();
            Cm93Set::open(&r, &d, &PreparedCache::new(tmp.path().join("cells"), PREPARED_CACHE_BYTES)).unwrap()
        });
        let base = dhruva_charts::builtin_basemap::open(tmp.path()).unwrap();
        println!("== wind {tws} kn from {from}; counts [rate refused, busy, leg calls, mask calls]");
        let h = H { q: ChartQuery::new(Arc::new(Real { set, base })), t0: Instant::now(),
            win: Cell::new((Instant::now(), 0)), n: Cell::new([0; 5]), said: RefCell::new(String::new()) };
        let spec = format!(r#"{{"start":{{"lat_deg":18.9075,"lon_deg":72.848833}},"end":{{"lat_deg":16.568,"lon_deg":73.32}},
            "departure_ms":1798630000000,"boat":{{"typical":"sail-35"}},"clearance_m":185.2,
            "wind":{{"hand":{{"tws_kn":{tws},"from_deg":{from}}}}}}}"#);
        match job::run_compute(&h, &spec) {
            Ok(d) => {
                let s = &d.summary;
                println!("{:.1}s: {} | {} | {:.1} nm, {} points, {} unchecked legs, {} isochrones, digest {} {:?}",
                    h.t0.elapsed().as_secs_f64(), s.status, s.message, s.distance_nm, s.route.len(), s.unchecked_legs, s.isochrones, s.digest, h.n.get());
                println!("warnings {:?}", s.warnings);
                let legs: Vec<_> = s.route.windows(2).map(|w| p::ChartSegment {
                    from: p::LatLon { lat_deg: w[0].lat_deg, lon_deg: w[0].lon_deg }, to: p::LatLon { lat_deg: w[1].lat_deg, lon_deg: w[1].lon_deg } }).collect();
                std::thread::sleep(Duration::from_secs(5));
                let c = h.q.check_segments(&legs, &p::ChartOptions { min_depth_m: 5.0, clearance_m: 185.2 }).unwrap();
                println!("route asked again here: {:?}", c.iter().map(|r| format!("{:?}", r.class)).collect::<Vec<_>>());
            }
            Err(e) => println!("{:.1}s: error {e}", h.t0.elapsed().as_secs_f64()),
        }
    }
}
