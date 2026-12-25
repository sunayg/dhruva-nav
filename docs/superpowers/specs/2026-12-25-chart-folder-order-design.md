# Chart folder order: show, hide and reorder from the Charts sheet — design

Date: 2026-12-25. Status: approved by the user (2026-12-25), with one
change: CM93 moves like the other folders. Issue #106.

This changes one approved rule. "What shows on the chart"
(`2026-12-21-what-shows-on-the-chart-design.md`, "Layer order" and decision
11) fixed the order: official charts over tile packs. That order becomes
the **default**, and the user can change it.

## UI (as the two mocks the user liked)

Today's Charts sheet; groups and Tides don't change. In "Charts here",
headed "Charts here · top draws over bottom", each folder row gets:
- an **eye** on the left, in place of today's switch. It calls the same
  saved `set_folder_on`, and today's "only chart here" lock still applies
  (the eye is greyed);
- a **drag handle** on the right. Dragging a row changes the order, which
  is saved.

Tapping a row still opens its charts. The base map is not listed. Eye and
handle are `DhruvaSizes.tapFloor` square (48 / 40 px), and rows are
`sheetRow` high. Night uses the theme's red on black. A hidden row also
says "hidden".

## The order rule

From the top down:
1. Overlays (tides, later AIS), as today.
2. **Chart folders in the user's saved order, top row on top, across
   kinds.** Vector, scanned, imagery and CM93 folders can interleave. A
   pack file belongs to its folder, and a CM93 set to its folder too, with a
   row and a drag handle like any other. Inside one folder the most
   detailed chart stays on top, as today.
3. The base map, always under every folder (the user's change: only the
   base map stays at the bottom).

Only the drawing order changes. Which charts draw at a zoom (the reference
chart and its coarser neighbours, packs kept or dropped by zoom in
`Quilt::select`) stays as today.

**Default order** for folders the user has never placed gives today's
picture:
- folders with `type=overlay` packs first;
- then folders with KAP or vector charts, the most detailed first (by each
  folder's best scale);
- then the other pack folders, the same way;
- then CM93 folders (today CM93 draws under every other chart).

## What is saved, and where

A new setting, `chart_folder_order`, sits next to `charts_off` and
`chart_folder_names` in the settings store. It holds a JSON list of
normalised folder paths, top first, written in full after each drag.
Hiding stays in `charts_off`.

The engine builds the order it uses from that list:
- paths in the list that are chart folders now, in list order;
- every other chart folder in its default place among them.

## Engine change

- **`Quilt`** gets a folder rank (folder path → position) when the catalog
  or the order changes.
- **`Quilt::select`** still picks the same charts. It then sorts them by
  (folder rank, then most detailed on top within the folder) instead of by
  scale alone. CM93 sets are ranked like any chart. Only base maps stay
  first, so they draw under everything.
- **Bands.** Today the app draws one raster `TileLayer` (base map, CM93,
  KAPs, packs), then `VectorChartLayer` (ENCs), then the overlay-pack layer.
  To interleave, the ordered folders are split into bands: runs of one
  family, raster (KAP, MBTiles) or vector (ENC). `render_tile` and
  `vector_tile` take a band index, and each draws only its band's folders.
  CM93 counts as raster. The base map goes in the lowest raster band, or
  in a band of its own when the lowest band is vector.
- With the default order there are today's three layers, so nothing
  changes for anyone who never drags.

## Through `api.rs`

- `chart_folder_order() -> Vec<String>`: the order in use, top first.
- `set_chart_folder_order(folders: Vec<String>)`: saves it, rebuilds the
  quilt ranks and sends `ChartsChanged`, as `set_folder_on` does. Unknown
  paths give `InvalidInput`, and nothing changes.
- `chart_bands() -> Vec<ChartBandDto>`: each band's family, top first. The
  app builds one `TileLayer` per raster band and one `VectorChartLayer` per
  vector band, and passes the band index to `render_tile` / `vector_tile`.
  Tile keys gain the order's generation, so no old tile stays on screen.
  Caches stay bounded per layer.
- `charts_here` lists the folders in the order in use, so the sheet shows
  what the map draws. The Dart `EngineApi` and `FakeEngineApi` get the same
  calls (generated bridge code is not edited by hand).

## Safety

Order and hiding change only what is drawn. Alarms, route following, the
anchor watch, MOB and the boat never read them. There is no network, and
it works with AI off. The base map always draws, and today's "Your charts
here are switched off" message stays, so the map is never blank and
silent.

## Tests (each written first)

Rust:
- the default order gives today's stacking for KAP, ENC, overlay pack,
  pack, CM93 and base map;
- a saved order draws by folder first, then most detailed on top within a
  folder, across kinds;
- bands: raster / vector / raster from a saved order; three bands in the
  default order; the base map always lowest; a CM93 folder dragged above
  a KAP folder draws over it;
- **a missing folder:** the saved order names a folder that no longer
  exists. It is skipped, the others keep their order, the setting is not
  rewritten, and the folder takes its old place when it comes back;
- **a new folder:** it takes its default place, and the saved folders keep
  theirs;
- **an empty or unreadable order:** the default order, never a panic. An
  unreadable value is reported with the other settings errors;
- `set_chart_folder_order` with an unknown path is `InvalidInput`, and the
  saved order is unchanged;
- hiding or reordering every folder changes no route-following or
  anchor-watch output.

Flutter, in Comfortable and Compact, Day and Night (Linux and Android
density):
- each row has an eye and a handle of at least `tapFloor`, and a hidden row
  says "hidden";
- a drag calls `set_chart_folder_order` with the new order, and the list
  redraws in it;
- the locked eye is disabled, with "only chart here";
- the map builds one layer per band, in band order (`FakeEngineApi`);
- Night has no white in the sheet.
