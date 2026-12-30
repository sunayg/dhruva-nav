// SPDX-License-Identifier: GPL-3.0-or-later

pub mod geo;
pub mod mode;
pub mod names;
pub mod sun;
pub mod tiles;
pub mod wmm;

pub use geo::{
    Bounds, LatLon, M_PER_NM, RasterClip, along_track_nm, bearing_deg, cross_track_nm, destination,
    distance_nm, norm_lon, rings_contain, unwrap_lons,
};
pub use mode::ColourMode;
pub use sun::{
    SunEvent, colour_at, ends_hand_choice, hand_ends, next_event, sun_altitude_deg, valid_place,
};
pub use tiles::{
    TileId, lonlat_to_world_px, tile_bounds, world_px_to_lonlat, wrap_offsets, zoom_for_scale,
};
pub use wmm::{MagField, MagZone, WmmError, WmmModel, decimal_year};
