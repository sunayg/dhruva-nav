# Natural Earth land (built-in base map)

World land polygons from Natural Earth, version 4.1.0, downloaded
2026-12-20 from https://naciscdn.org/naturalearth/ :

| File here                  | Natural Earth file   | Scale  |
|----------------------------|----------------------|--------|
| `basemap_crude_10x10.*`    | `ne_110m_land`       | 1:110m |
| `basemap_low.*`            | `ne_50m_land`        | 1:50m  |

Only the `.shp` and `.shx` files are kept, renamed so the shapefile base map
reader (`src/basemap_shp.rs`) takes them as its two coarsest levels.

Licence: public domain (https://www.naturalearthdata.com/about/terms-of-use/).
No permission or credit is needed. Made with Natural Earth.
